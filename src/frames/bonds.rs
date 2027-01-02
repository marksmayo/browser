//! What scripts may not do because of the frame their document is in (`sandbox.rs`, `policy.rs`), and who they
//! are in the first place. This belongs to `js.rs`.
//!
//! Documents of one origin share an engine, and a script of one can call what another holds. So who asks
//! is read off the calls that are under way: whatever a document among them is denied, is denied.

use super::*;
use crate::sandbox::{self, Flags};

thread_local! {
    /// The windows of the frames of the page's own origin, and the document each is of. A window that is gone
    /// stays, as its functions may still be called.
    static VIEWS: RefCell<Vec<(Gc<Obj>, NodeId)>> = const { RefCell::new(Vec::new()) };
}

/// A new page: the windows of the old one's frames are no more.
pub(super) fn new_page() {
    VIEWS.with(|v| v.borrow_mut().clear());
    SENT.with(|s| s.borrow_mut().clear());
}

/// The documents in frames that the calls under way are of, the innermost first.
fn actors(ctx: &Vm) -> Vec<NodeId> {
    VIEWS.with(|v| {
        let v = v.borrow();
        let mut out = Vec::new();
        if !v.is_empty() {
            for f in ctx.frames.iter().rev() {
                if let Some(d) = v.iter().find(|d| d.0 == f.realm.global).map(|d| d.1).filter(|d| !out.contains(d)) {
                    out.push(d);
                }
            }
        }
        out
    })
}

/// The document whose script asks, if that is in a frame: not the one whose function it calls.
pub(super) fn speaker(ctx: &Vm) -> Option<NodeId> {
    let own = |name: &str| name.ends_with(".js") && !name.contains(':');
    // SAFETY: the code of a call that is under way is there.
    let asks = ctx.frames.iter().rev().find(|f| !own(unsafe { &(&*f.code).program.source.name })).map(|f| f.realm.global)?;
    VIEWS.with(|v| v.borrow().iter().find(|d| d.0 == asks).map(|d| d.1))
}

/// Is a document in a frame of another, or that one itself?
fn inside(dom: &Dom, outer: NodeId, doc: NodeId) -> bool {
    let mut at = doc;
    for _ in 0..64 {
        if at == outer {
            return true;
        }
        match dom.frames.get(&at) {
            Some(&f) => at = dom.top(f),
            None => return false,
        }
    }
    false
}

/// May what is denied this much send the outermost page elsewhere?
fn may_top(f: Flags) -> bool {
    !f.has(Flags::TOP) || (!f.has(Flags::TOP_ACTED) && crate::apart::lately())
}

/// May the scripts that are running, or a link in `by`, send a document elsewhere, or with `child` a frame in it?
fn may_go(ctx: &Vm, to: NodeId, child: bool, by: Option<NodeId>) -> bool {
    let who: Vec<NodeId> = actors(ctx).into_iter().chain(by).collect();
    host(|h| {
        who.into_iter().all(|d| {
            let f = sandbox::of(d);
            if to == Dom::ROOT && d != Dom::ROOT && !child && !crate::apart::framed() { may_top(f) } else { !f.has(Flags::OTHERS) || inside(&h.dom, d, to) }
        })
    })
}

/// May the scripts that are running use a feature (see `policy`)?
pub(crate) fn permits(ctx: &Vm, feature: &str) -> bool {
    crate::policy::allows(Dom::ROOT, feature) && actors(ctx).into_iter().all(|d| crate::policy::allows(d, feature))
}

thread_local!(static SENT: RefCell<Vec<(Url, Vec<u8>, String)>> = const { RefCell::new(Vec::new()) });

/// What a form in a frame sends, until the frame goes there.
pub(super) fn posted(url: &Url) -> Option<(String, Vec<u8>)> {
    SENT.with(|s| {
        let mut s = s.borrow_mut();
        let i = s.iter().position(|s| s.0 == *url)?;
        let (_, body, kind) = s.remove(i);
        Some((kind, body))
    })
}

pub(super) fn post(url: Url, what: Option<(String, Vec<u8>)>) {
    drop(posted(&url));
    if let Some((kind, body)) = what {
        SENT.with(|s| s.borrow_mut().push((url, body, kind)));
    }
}

pub(super) fn natives(v: &mut Vec<(&'static str, NativeFn)>) {
    // __frameBox(frame): what the document in a frame is denied, if it is loaded now; __box(document): what one is
    v.push(("__frameBox", |_, _, a| Ok(Value::from(id_arg(a, 0).map_or(0, |el| host(|h| crate::apart::denied(&h.dom, el).0)) as f64))));
    v.push(("__box", |_, _, a| Ok(Value::from(sandbox::of(id_arg(a, 0).unwrap_or(0)).0 as f64))));
    // __viewOf(window, document): that is the window of a document in a frame
    v.push(("__viewOf", |_, _, a| {
        if let (Some(w), Some(doc)) = (a.get(0).to_obj(), id_arg(a, 1)) {
            VIEWS.with(|v| {
                let mut v = v.borrow_mut();
                v.retain(|k| k.0 != w);
                v.push((w, doc));
            });
        }
        Ok(UNDEFINED)
    }));
    // __who() -> the window whose script asks, or null for the page's
    v.push(("__who", |ctx, _, _| {
        let doc = speaker(ctx);
        Ok(VIEWS.with(|v| v.borrow().iter().find(|d| Some(d.1) == doc).map_or(NULL, |d| Value::obj(d.0))))
    }));
    // __mayGo(document, a frame in it, the document of the link that says so)
    v.push(("__mayGo", |ctx, _, a| {
        let child = ctx.truthy(a.get(1));
        Ok(Value::from(may_go(ctx, id_arg(a, 0).unwrap_or(0), child, id_arg(a, 2))))
    }));
    v.push(("__permits", |ctx, _, a| {
        let what = str_arg(a, 0, ctx)?;
        Ok(Value::from(permits(ctx, &what)))
    }));
    // __farGive(frame, text or null): what the page of its own in that frame is to show, which no server sends
    v.push(("__farGive", |ctx, _, a| {
        let Some(el) = id_arg(a, 0) else { return Ok(UNDEFINED) };
        let (at, text) = if a.get(1).is_nullish() { ("about:blank", String::new()) } else { ("about:srcdoc", str_arg(a, 1, ctx)?) };
        if let Ok(url) = Url::parse(at) {
            crate::apart::hold(el, crate::net::Resource::local(text.into_bytes(), "text/html; charset=utf-8".into(), &url));
        }
        Ok(UNDEFINED)
    }));
    // __farPart(frame, address) -> whether that is another part of what the page in it shows, where it is now
    v.push(("__farPart", |ctx, _, a| {
        let to = str_arg(a, 1, ctx)?;
        Ok(Value::from(id_arg(a, 0).zip(Url::parse(&to).ok()).is_some_and(|(el, url)| crate::apart::part(el, &url))))
    }));
    // __sendForm(form, by) -> where a form in a frame goes, or null; what it sends is kept for when the frame goes there
    v.push(("__sendForm", |ctx, _, a| {
        let Some(f) = id_arg(a, 0) else { return Ok(NULL) };
        let by = id_arg(a, 1);
        let sent = host(|h| crate::forms::submission(&h.dom, f, by, &h.base_of(f)));
        Ok(sent.map_or(NULL, |(url, what)| {
            let to = s(url.as_str(), ctx);
            post(url, what);
            to
        }))
    }));
    // __openTab(address, the document of the link) -> whether a tab of its own is opened for it: only just after the
    // user did something, and not in a sandbox that does not allow it
    v.push(("__openTab", |ctx, _, a| {
        let (to, doc) = (str_arg(a, 0, ctx)?, id_arg(a, 1).unwrap_or(0));
        let url = Url::parse(&to).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
        Ok(Value::from(url.is_some_and(|u| crate::apart::open_tab(u, sandbox::of(doc)))))
    }));
}

/// May the scripts that are running, or a link in `by`, which are in frames of this page, send what is around
/// this page elsewhere? (Whether the page itself may is for `apart::go_up` to say.)
pub(super) fn may_leave(ctx: &Vm, top: bool, by: Option<NodeId>) -> bool {
    actors(ctx).into_iter().chain(by).filter(|&d| d != Dom::ROOT).all(|d| {
        let f = sandbox::of(d);
        if top { may_top(f) } else { !f.has(Flags::OTHERS) }
    })
}
