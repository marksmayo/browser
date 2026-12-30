//! Loading JavaScript modules: finding them by address or import map, once each.

use crate::net::decode_text;
use boa_engine::module::{ModuleLoader, ModuleRequest, Referrer};
use boa_engine::realm::Realm;
use boa_engine::{js_string, Context, JsNativeError, JsObject, JsResult, JsString, Module, Source};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use url::Url;

/// Specifiers and what they stand for, longest first so that prefixes are tried in order.
type Names = Vec<(String, Option<Url>)>;

/// The modules of one global object: the page's, or a frame's.
struct World {
    realm: Realm,
    modules: HashMap<String, Module>,
    imports: Names,
    scopes: Vec<(String, Names)>,
}

#[derive(Default)]
pub struct Loader {
    worlds: RefCell<Vec<World>>,
}

fn names(v: &serde_json::Value, base: &Url) -> Names {
    let mut out: Names = v
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, to)| {
            // Keys that are addresses are compared as addresses.
            let key = address(k, base).map_or_else(|| k.clone(), |u| u.to_string());
            (key, to.as_str().and_then(|t| address(t, base)))
        })
        .collect();
    out.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    out
}

/// A specifier that is an address: absolute, or starting with "/", "./" or "../".
fn address(s: &str, base: &Url) -> Option<Url> {
    if s.starts_with('/') || s.starts_with("./") || s.starts_with("../") { base.join(s).ok() } else { Url::parse(s).ok() }
}

fn look_up(names: &Names, spec: &str) -> Option<Option<Url>> {
    names.iter().find_map(|(k, to)| {
        if k == spec {
            return Some(to.clone());
        }
        let rest = spec.strip_prefix(k.as_str()).filter(|_| k.ends_with('/'))?;
        Some(to.as_ref().and_then(|t| t.join(rest).ok()))
    })
}

impl Loader {
    fn world<R>(&self, realm: &Realm, f: impl FnOnce(&mut World) -> R) -> R {
        let mut worlds = self.worlds.borrow_mut();
        let at = worlds.iter().position(|w| w.realm == *realm).unwrap_or_else(|| {
            worlds.push(World { realm: realm.clone(), modules: HashMap::new(), imports: Vec::new(), scopes: Vec::new() });
            worlds.len() - 1
        });
        f(&mut worlds[at])
    }

    /// Take in the contents of a `<script type="importmap">`.
    pub fn import_map(&self, realm: &Realm, json: &str, base: &Url) -> Result<(), String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        self.world(realm, |w| {
            w.imports.extend(names(&v["imports"], base));
            w.imports.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            for (scope, list) in v["scopes"].as_object().into_iter().flatten() {
                if let Ok(u) = base.join(scope) {
                    w.scopes.push((u.to_string(), names(list, base)));
                }
            }
            w.scopes.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        });
        Ok(())
    }

    pub fn resolve(&self, realm: &Realm, spec: &str, from: &Url) -> Option<Url> {
        let direct = address(spec, from);
        let name = direct.as_ref().map_or_else(|| spec.to_string(), |u| u.to_string());
        self.world(realm, |w| {
            let scoped = w.scopes.iter().filter(|(s, _)| from.as_str() == s || (s.ends_with('/') && from.as_str().starts_with(s.as_str()))).find_map(|(_, n)| look_up(n, &name));
            scoped.or_else(|| look_up(&w.imports, &name)).unwrap_or(direct)
        })
    }

    /// Parse a module's text under its address.
    pub fn parse(&self, realm: &Realm, code: &str, url: &Url, ctx: &mut Context) -> JsResult<Module> {
        Module::parse(Source::from_bytes(code.as_bytes()).with_path(Path::new(url.as_str())), Some(realm.clone()), ctx)
    }

    pub fn load(&self, realm: &Realm, url: &Url, json: bool, ctx: &mut Context) -> JsResult<Module> {
        let key = format!("{}{url}", if json { "json " } else { "" });
        if let Some(m) = self.world(realm, |w| w.modules.get(&key).cloned()) {
            return Ok(m);
        }
        let failed = || JsNativeError::typ().with_message(format!("Failed to fetch dynamically imported module: {url}"));
        let r = crate::js::fetch(url).filter(|r| (200..300).contains(&r.status)).ok_or_else(failed)?;
        let text = decode_text(&r.bytes, &r.content_type);
        let m = if json { Module::parse_json(JsString::from(text.as_str()), ctx)? } else { self.parse(realm, &text, &r.url, ctx)? };
        self.world(realm, |w| w.modules.insert(key, m.clone()));
        Ok(m)
    }
}

fn address_of(path: Option<&Path>) -> Option<Url> {
    path.and_then(|p| p.to_str()).and_then(|p| Url::parse(p).ok())
}

impl ModuleLoader for Loader {
    async fn load_imported_module(self: Rc<Self>, referrer: Referrer, request: ModuleRequest, context: &RefCell<&mut Context>) -> JsResult<Module> {
        let realm = match &referrer {
            Referrer::Module(m) => m.realm().clone(),
            Referrer::Realm(r) => r.clone(),
            Referrer::Script(s) => s.realm().clone(),
        };
        let from = address_of(referrer.path()).unwrap_or_else(crate::js::base);
        let spec = request.specifier().to_std_string_lossy();
        let json = request.get_attribute("type").is_some_and(|t| t == &js_string!("json"));
        let url = self.resolve(&realm, &spec, &from).ok_or_else(|| JsNativeError::typ().with_message(format!("Failed to resolve module specifier \"{spec}\"")))?;
        self.load(&realm, &url, json, &mut context.borrow_mut())
    }

    fn init_import_meta(self: Rc<Self>, meta: &JsObject, module: &Module, ctx: &mut Context) {
        let url = address_of(module.path()).unwrap_or_else(crate::js::base);
        let _ = meta.set(js_string!("url"), JsString::from(url.as_str()), false, ctx);
        let me = self.clone();
        // SAFETY: the closure holds a loader and an address, neither of which the garbage collector tracks.
        let resolve = unsafe {
            boa_engine::NativeFunction::from_closure(move |_, a, ctx| {
                let spec = a.first().cloned().unwrap_or_default().to_string(ctx)?.to_std_string_lossy();
                let realm = ctx.realm().clone();
                let u = me.resolve(&realm, &spec, &url).ok_or_else(|| JsNativeError::typ().with_message(format!("Failed to resolve module specifier \"{spec}\"")))?;
                Ok(JsString::from(u.as_str()).into())
            })
        };
        let f = boa_engine::object::FunctionObjectBuilder::new(module.realm(), resolve).name(js_string!("resolve")).length(1).build();
        let _ = meta.set(js_string!("resolve"), f, false, ctx);
    }
}
