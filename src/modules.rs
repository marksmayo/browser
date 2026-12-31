//! Loading JavaScript modules: finding them by address or import map, once each.

use crate::net::decode_text;
use brio::realm::Realm;
use brio::Gc;
use std::cell::RefCell;
use std::rc::Rc;
use url::Url;

/// Specifiers and what they stand for, longest first so that prefixes are tried in order.
type Table = Vec<(String, Option<Url>)>;

/// The modules of one global object: the page's, or a frame's.
struct World {
    realm: Gc<Realm>,
    imports: Table,
    scopes: Vec<(String, Table)>,
}

#[derive(Default)]
pub struct Loader {
    worlds: RefCell<Vec<World>>,
}

fn names(v: &serde_json::Value, base: &Url) -> Table {
    let mut out: Table = v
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

fn look_up(names: &Table, spec: &str) -> Option<Option<Url>> {
    names.iter().find_map(|(k, to)| {
        if k == spec {
            return Some(to.clone());
        }
        let rest = spec.strip_prefix(k.as_str()).filter(|_| k.ends_with('/'))?;
        Some(to.as_ref().and_then(|t| t.join(rest).ok()))
    })
}

impl Loader {
    fn world<R>(&self, realm: Gc<Realm>, f: impl FnOnce(&mut World) -> R) -> R {
        let mut worlds = self.worlds.borrow_mut();
        let at = worlds.iter().position(|w| w.realm == realm).unwrap_or_else(|| {
            worlds.push(World { realm, imports: Vec::new(), scopes: Vec::new() });
            worlds.len() - 1
        });
        f(&mut worlds[at])
    }

    /// Take in the contents of a `<script type="importmap">`.
    pub fn import_map(&self, realm: Gc<Realm>, json: &str, base: &Url) -> Result<(), String> {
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

    pub fn resolve(&self, realm: Gc<Realm>, spec: &str, from: &Url) -> Option<Url> {
        let direct = address(spec, from);
        let name = direct.as_ref().map_or_else(|| spec.to_string(), |u| u.to_string());
        self.world(realm, |w| {
            let scoped = w.scopes.iter().filter(|(s, _)| from.as_str() == s || (s.ends_with('/') && from.as_str().starts_with(s.as_str()))).find_map(|(_, n)| look_up(n, &name));
            scoped.or_else(|| look_up(&w.imports, &name)).unwrap_or(direct)
        })
    }
}

/// How the engine finds modules: by the import maps in a loader, over the network.
pub struct Names(pub Rc<Loader>);

impl brio::vm::Host for Names {
    fn resolve(&mut self, name: &str, from: &str, realm: Gc<Realm>) -> Result<String, String> {
        let from = Url::parse(from).unwrap_or_else(|_| crate::js::base());
        self.0.resolve(realm, name, &from).map(String::from).ok_or_else(|| format!("Failed to resolve module specifier \"{name}\""))
    }

    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        // What a module brings in is a script of the page, and held to its policy.
        let found = Url::parse(full).ok().filter(crate::csp::allows_import).and_then(|u| crate::js::fetch(&u)).filter(|r| (200..300).contains(&r.status));
        let r = found.ok_or_else(|| format!("Failed to fetch dynamically imported module: {full}"))?;
        Ok((r.url.into(), decode_text(&r.bytes, &r.content_type).encode_utf16().collect()))
    }
}
