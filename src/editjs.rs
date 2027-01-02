//! What `edit.js` asks of the native side: where a caret can stand, and the past of text fields.

use super::*;
use crate::select::{Grain, Point};
use crate::stops::{Stop, Stops};

/// Work with the places in what is edited around a node.
fn places<R>(n: NodeId, f: impl FnOnce(&Dom, &StyleTree, &Stops) -> R) -> Option<R> {
    host(|h| {
        let top = crate::editing::host(&h.dom, n)?;
        let doc = h.dom.top(top);
        h.style_all(doc)?;
        let styles = h.styles.get(&doc)?;
        Some(f(&h.dom, styles, &Stops::new(&h.dom, styles, top)))
    })
}

fn point_arg(a: Args, ctx: &mut Vm) -> Res<Option<Point>> {
    let at = or_zero(a, 1, ctx)? as usize;
    Ok(id_arg(a, 0).map(|node| Point { node, at }))
}

/// A field being typed into, and its text.
fn field(a: Args) -> Option<NodeId> {
    id_arg(a, 0).filter(|&n| host(|h| h.dom.ui.focus == Some(n) && h.dom.element(n).is_some_and(crate::forms::is_text_field)))
}

pub fn natives(v: &mut Vec<(&'static str, NativeFn)>) {
    // __edFile(): editing itself, read when a page first does any
    v.push(("__edFile", |ctx, _, _| {
        ctx.eval(include_str!("edit.js"), "edit.js")?;
        Ok(UNDEFINED)
    }));
    // __edMode(node) -> how it can be edited: 0 not at all, 1 as text alone, 2 as rich text
    v.push(("__edMode", |_, _, a| {
        let mode = id_arg(a, 0).and_then(|n| host(|h| crate::editing::mode(&h.dom, n)));
        Ok(Value::from(match mode { None => 0.0, Some(crate::editing::Mode::Plain) => 1.0, Some(crate::editing::Mode::Rich) => 2.0 }))
    }));
    // __edHost(node) -> the element that is edited as a whole which it is in, or null
    v.push(("__edHost", |_, _, a| {
        Ok(id_arg(a, 0).and_then(|n| host(|h| crate::editing::host(&h.dom, n))).map_or(NULL, |n| Value::from(n as f64)))
    }));
    // __edAt(node, offset) -> which place that is, the last there is, its node and offset; then what
    // is before it and what after: the character, where that begins and ends, and the element if it is one
    v.push(("__edAt", |ctx, _, a| {
        let Some(p) = point_arg(a, ctx)? else { return Ok(NULL) };
        let Some((i, last, own, before, after)) = places(p.node, |dom, styles, all| {
            let i = all.index(dom, styles, p);
            (i, all.list.len() - 1, all.list[i].p, i.checked_sub(1).map(|k| all.list[k]), all.list[i])
        }) else {
            return Ok(NULL);
        };
        let mut out: Vec<Value> = [i, last, own.node, own.at].map(|v| Value::from(v as f64)).to_vec();
        let mut side = |stop: Option<Stop>, ctx: &mut Vm| match stop {
            Some(x) => {
                out.push(s_of(x.c, ctx));
                out.extend([x.own.node, x.own.at, x.end.node, x.end.at].map(|v| Value::from(v as f64)));
                out.push(Value::from(x.mark.map_or(-1.0, |m| m as f64)));
            }
            None => out.extend([s("", ctx), NULL, NULL, NULL, NULL, NULL]),
        };
        side(before, ctx);
        side(Some(after), ctx);
        Ok(array(out, ctx))
    }));
    // __edStep(node, offset, back, granularity) -> [node, offset]
    v.push(("__edStep", |ctx, _, a| {
        let (back, by) = (ctx.truthy(a.get(2)), Grain::parse(&str_arg(a, 3, ctx)?));
        let (Some(p), Some(by)) = (point_arg(a, ctx)?, by) else { return Ok(NULL) };
        let to = places(p.node, |dom, styles, all| all.list[all.step(all.index(dom, styles, p), back, by)].p);
        Ok(to.map_or(NULL, |p| array([p.node, p.at].map(|v| Value::from(v as f64)), ctx)))
    }));
    // __edDesign(document, on): all of a document can be edited
    v.push(("__edDesign", |ctx, _, a| {
        let on = ctx.truthy(a.get(1));
        if let Some(doc) = id_arg(a, 0) {
            host(|h| {
                if on { h.dom.editing.design.insert(doc) } else { h.dom.editing.design.remove(&doc) };
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    // __edColour(text) -> a colour as `<font>` has it, or null if it is none
    v.push(("__edColour", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        let Some(c) = crate::manifest::color(&text) else { return Ok(NULL) };
        let out = if c.a == 255 { format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b) } else { crate::computed::color(c) };
        Ok(s(&out, ctx))
    }));
    // __edFieldWas(id): a script is about to do to a text field what the user might, and could undo
    v.push(("__edFieldWas", |_, _, a| {
        if let Some(n) = field(a) {
            host(|h| {
                let was = (crate::forms::raw(&h.dom, n), h.dom.ui.caret);
                h.dom.editing.past.keep(was);
            });
        }
        Ok(UNDEFINED)
    }));
    // __edComposing(host|null, text node, from, to, and the part being converted or -1): what an input method is putting together
    v.push(("__edComposing", |ctx, _, a| {
        let (node, mut at) = (id_arg(a, 1), [0.0; 4]);
        for (i, v) in at.iter_mut().enumerate() {
            *v = or_zero(a, i + 2, ctx)?;
        }
        let new = id_arg(a, 0).zip(node).map(|(host, node)| {
            let part = (at[2] >= 0.0).then_some((at[2] as usize, at[3] as usize));
            crate::editing::Composing { host, node, from: at[0] as usize, to: at[1] as usize, part, text: Vec::new() }
        });
        host(|h| {
            h.dom.editing.composing = new.map(|mut c| {
                c.text = c.read(&h.dom);
                c
            });
            h.touch();
        });
        Ok(UNDEFINED)
    }));
    // __edFieldPast(id, redo) -> whether there is anything to undo or redo in it
    v.push(("__edFieldPast", |ctx, _, a| {
        let redo = ctx.truthy(a.get(1));
        Ok(Value::from(field(a).is_some() && host(|h| h.dom.editing.past.has(redo))))
    }));
    // __edFieldTurn(id, redo) -> whether that was done
    v.push(("__edFieldTurn", |ctx, _, a| {
        let redo = ctx.truthy(a.get(1));
        let Some(n) = field(a) else { return Ok(Value::from(false)) };
        let done = host(|h| {
            let now = (crate::forms::raw(&h.dom, n), h.dom.ui.caret);
            let Some((text, at)) = h.dom.editing.past.turn(redo, now) else { return false };
            h.dom.values.insert(n, text);
            (h.dom.ui.caret, h.dom.ui.anchor) = (at, at);
            h.touch();
            true
        });
        Ok(Value::from(done))
    }));
}

fn s_of(c: char, ctx: &mut Vm) -> Value {
    s(c.encode_utf8(&mut [0; 4]), ctx)
}
