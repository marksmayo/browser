//! What scripts ask of windows of other origins, near and far (`apart/ways.rs`). This belongs to `js.rs`.

use super::*;
use crate::apart::ways::{self, Way};

/// A way as scripts write it: how many documents up, and the elements to go down by, as in `1:20,7`.
fn way(a: Args, i: usize, ctx: &mut Vm) -> Res<Way> {
    let text = str_arg(a, i, ctx)?;
    let (up, down) = text.split_once(':').unwrap_or(("0", ""));
    Ok(Way { up: up.parse().unwrap_or(0), down: down.split(',').filter_map(|n| n.parse().ok()).collect() })
}

pub(super) fn written(w: &Way) -> String {
    format!("{}:{}", w.up, w.down.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","))
}

pub(super) fn natives(v: &mut Vec<(&'static str, NativeFn)>) {
    // __farSay(way, target origin, text, ...buffers): a message for the window there
    v.push(("__farSay", |ctx, _, a| {
        let (to, target, data) = (way(a, 0, ctx)?, str_arg(a, 1, ctx)?, message(a, 2, ctx)?);
        let by = bonds::speaker(ctx);
        // Where it comes from is for the browser to say, not for the script.
        host(|h| ways::post(&h.dom, &crate::sandbox::origin(&h.base), by.and_then(|d| h.dom.frames.get(&d).copied()), to, data, target));
        Ok(UNDEFINED)
    }));
    // __farAway(way, address, the document of the link that says so) -> whether it may send the window there
    v.push(("__farAway", |ctx, _, a| {
        let (to, url) = (way(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let top = crate::apart::above().is_some_and(|l| l.len() == to.up) && to.down.is_empty();
        let may = bonds::may_leave(ctx, top, id_arg(a, 2));
        Ok(Value::from(may && host(|h| Url::parse(&url).is_ok_and(|url| {
            let body = bonds::posted(&url);
            ways::go(url, to, &h.base, body)
        }))))
    }));
    // __farIn(way) -> the frames in the window there: element, name, and so on; __framesIn(document): in one here
    v.push(("__farIn", |ctx, _, a| {
        let to = way(a, 0, ctx)?;
        pairs(ways::inner(&to), ctx)
    }));
    v.push(("__framesIn", |ctx, _, a| {
        let doc = id_arg(a, 0).unwrap_or(Dom::ROOT);
        pairs(host(|h| ways::listed(&h.dom, doc)), ctx)
    }));
    v.push(("__framesNew", |_, _, _| {
        ways::stale();
        Ok(UNDEFINED)
    }));
    // __places(how many there are now) -> how many there are to go back and on among
    v.push(("__places", |ctx, _, a| {
        if !a.get(0).is_undef() {
            ways::set_places(or_zero(a, 0, ctx)? as usize);
        }
        Ok(Value::from(ways::places() as f64))
    }));
    // __walkUp(by, only among places of this page): the outermost page is to go back or on
    v.push(("__walkUp", |ctx, _, a| {
        let (by, only) = (or_zero(a, 0, ctx)? as i32, ctx.truthy(a.get(1)));
        crate::apart::walk_up(by, only);
        Ok(UNDEFINED)
    }));
    // __farHop(frame, by, address, state): among those the document there made; __farState(frame, state): what the next page there finds
    v.push(("__farHop", |ctx, _, a| {
        let (by, url, state) = (or_zero(a, 1, ctx)? as i32, str_arg(a, 2, ctx)?, str_arg(a, 3, ctx)?);
        if let Some(el) = id_arg(a, 0) {
            crate::apart::hop(el, by, url, state);
        }
        Ok(UNDEFINED)
    }));
    v.push(("__farState", |ctx, _, a| {
        let state = str_arg(a, 1, ctx)?;
        if let Some(el) = id_arg(a, 0) {
            ways::left(el, state);
        }
        Ok(UNDEFINED)
    }));
}

fn pairs(list: Vec<(NodeId, String)>, ctx: &mut Vm) -> Res {
    let items: Vec<Value> = list.into_iter().flat_map(|(n, name)| [Value::from(n as f64), s(&name, ctx)]).collect();
    Ok(array(items, ctx))
}
