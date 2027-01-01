//! Tests of the graph as a whole. What the nodes do by themselves is tested where they are.

use super::graph::{Act, Bus, DESTINATION, Graph, LISTENER, Make, Mode, Said, Sound};
use super::nodes::*;
use super::param::{Event, Param};
use super::sources::*;
use super::space::{Panner, Stereo};
use super::wave::Wave;
use std::sync::Arc;

pub fn fixed(v: f32) -> Param {
    Param::new(v, v, f32::MIN, f32::MAX, false, Arc::default())
}

/// An empty graph at 8000 frames a second.
pub fn graph(channels: usize, q: usize) -> Graph {
    let ears = [0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0];
    Graph::new(8000.0, q, channels, true, ears.map(fixed).into())
}

fn shape(inputs: usize, outputs: usize, params: Vec<Param>) -> Make {
    Make { inputs, outputs, count: 2, mode: Mode::Max, speakers: true, params }
}
const NOW: Act = Act::Start { at: 0.0, offset: 0.0, length: None };

/// A source of a steady number, playing from the start.
fn steady(g: &mut Graph, id: u32, v: f32) {
    g.add(id, Box::new(Constant::new(id)), shape(0, 1, vec![fixed(v)]));
    g.act(id, NOW);
}

fn hear(g: &mut Graph, blocks: usize) -> Vec<Vec<f32>> {
    let mut out: Vec<Vec<f32>> = Vec::new();
    for _ in 0..blocks {
        let b: &Bus = g.block();
        out.resize(b.ch.len(), Vec::new());
        out.iter_mut().zip(&b.ch).for_each(|(o, c)| o.extend(c));
    }
    out
}

#[test]
fn what_is_connected_is_heard_together_and_what_is_not_is_silent() {
    let mut g = graph(1, 128);
    steady(&mut g, 5, 0.25);
    steady(&mut g, 6, 0.5);
    g.add(7, Box::new(Gain), shape(1, 1, vec![fixed(2.0)]));
    g.connect(5, 0, 7, 0, false);
    g.connect(6, 0, 7, 0, false);
    g.connect(6, 0, 7, 0, false);
    assert_eq!(hear(&mut g, 1)[0][..], [0.0; 128]);
    g.connect(7, 0, DESTINATION, 0, false);
    assert_eq!(hear(&mut g, 1)[0][..], [1.5; 128]);
    // What a parameter is connected to is added to it.
    g.connect(5, 0, 7, 0, true);
    assert_eq!(hear(&mut g, 1)[0][..], [0.75 * 2.25; 128]);
    g.disconnect(6, 0, 7, 0, false);
    assert_eq!(hear(&mut g, 1)[0][..], [0.25 * 2.25; 128]);
}

#[test]
fn sources_start_and_stop_on_their_frames_and_say_so() {
    let mut g = graph(1, 128);
    g.add(5, Box::new(Constant::new(5)), shape(0, 1, vec![fixed(1.0)]));
    g.connect(5, 0, DESTINATION, 0, false);
    g.act(5, Act::Start { at: 100.0 / 8000.0, offset: 0.0, length: None });
    g.act(5, Act::Stop { at: 300.5 / 8000.0 });
    let out = hear(&mut g, 3);
    let on: Vec<usize> = (0..384).filter(|&i| out[0][i] == 1.0).collect();
    assert_eq!((on[0], *on.last().unwrap(), on.len()), (100, 300, 201));
    assert_eq!(g.cx.said, [Said::Ended(5)]);
}

#[test]
fn a_buffer_plays_from_where_it_is_told_round_and_round_and_at_other_speeds() {
    let play = |act: Act, more: Option<Act>, speed: f32| {
        let mut g = graph(1, 32);
        g.add(5, Box::new(Player::new(5)), shape(0, 1, vec![fixed(speed), fixed(0.0)]));
        g.connect(5, 0, DESTINATION, 0, false);
        g.act(5, Act::Sound(Some(Arc::new(Sound { rate: 8000.0, ch: vec![(0..10).map(|i| i as f32).collect()] }))));
        more.into_iter().for_each(|m| g.act(5, m));
        g.act(5, act);
        let out = hear(&mut g, 1).remove(0);
        (out, g.cx.said.len())
    };
    let from = |frames: f64, length: Option<f64>| Act::Start { at: 0.0, offset: frames / 8000.0, length: length.map(|l| l / 8000.0) };
    let (out, ended) = play(from(0.0, None), None, 1.0);
    assert_eq!((&out[..11], ended), (&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 0.0][..], 1));
    assert_eq!(play(from(7.0, Some(2.0)), None, 1.0).0[..4], [7.0, 8.0, 0.0, 0.0]);
    assert_eq!(play(from(0.0, None), None, 0.5).0[..5], [0.0, 0.5, 1.0, 1.5, 2.0]);
    assert_eq!(play(from(9.0, None), None, -2.0).0[..6], [9.0, 7.0, 5.0, 3.0, 1.0, 0.0]);
    let round = Act::Loop { on: true, from: 4.0 / 8000.0, to: 7.0 / 8000.0 };
    let (out, ended) = play(from(2.0, None), Some(round), 1.0);
    assert_eq!((&out[..8], ended), (&[2.0, 3.0, 4.0, 5.0, 6.0, 4.0, 5.0, 6.0][..], 0));
    // A place out of the buffer is its end, and a loop from before it starts with it.
    assert_eq!(play(from(20.0, None), None, -1.0).0[..3], [0.0, 9.0, 8.0]);
    let early = Act::Loop { on: true, from: -1.0, to: 2.0 / 8000.0 };
    assert_eq!(play(from(1.0, None), Some(early), 1.0).0[..4], [1.0, 0.0, 1.0, 0.0]);
    // With nothing to play it is over before it starts.
    assert_eq!(play(Act::Start { at: 1.0, offset: 0.0, length: None }, Some(Act::Sound(None)), 1.0), (vec![0.0; 32], 1));
}

#[test]
fn sound_goes_round_through_a_delay_and_only_there() {
    let mut g = graph(1, 128);
    steady(&mut g, 5, 1.0);
    g.act(5, Act::Stop { at: 1.0 / 8000.0 });
    g.add(6, Box::new(Gain), shape(1, 1, vec![fixed(0.5)]));
    let delay = Delay::new(1.0, &g.cx);
    g.add(7, Box::new(delay), shape(1, 1, vec![fixed(200.0 / 8000.0)]));
    g.connect(5, 0, 6, 0, false);
    g.connect(6, 0, 7, 0, false);
    g.connect(7, 0, 6, 0, false);
    g.connect(6, 0, DESTINATION, 0, false);
    let out = hear(&mut g, 6).remove(0);
    for (i, v) in out.iter().enumerate() {
        let want = match i { 0 => 0.5, 200 => 0.25, 400 => 0.125, 600 => 0.0625, _ => 0.0 };
        assert!((v - want).abs() < 1e-6, "{i}: {v}");
    }
    // The same ring without the delay.
    g.disconnect(6, 0, 7, 0, false);
    g.add(8, Box::new(Gain), shape(1, 1, vec![fixed(1.0)]));
    g.connect(6, 0, 8, 0, false);
    g.connect(8, 0, 6, 0, false);
    steady(&mut g, 9, 1.0);
    g.connect(9, 0, 6, 0, false);
    assert!(hear(&mut g, 2)[0].iter().all(|v| *v == 0.0));
}

#[test]
fn a_delay_shorter_than_a_block_is_as_short_as_it_says_outside_of_a_ring() {
    let mut g = graph(1, 128);
    steady(&mut g, 5, 1.0);
    let delay = Delay::new(0.1, &g.cx);
    g.add(7, Box::new(delay), shape(1, 1, vec![fixed(10.5 / 8000.0)]));
    g.connect(5, 0, 7, 0, false);
    g.connect(7, 0, DESTINATION, 0, false);
    let out = hear(&mut g, 1).remove(0);
    assert!(out[..10].iter().all(|v| *v == 0.0) && (out[10] - 0.5).abs() < 1e-4 && out[11..].iter().all(|v| *v == 1.0));
}

#[test]
fn nodes_nobody_can_reach_go_once_they_have_nothing_to_say() {
    let mut g = graph(1, 128);
    steady(&mut g, 5, 1.0);
    g.act(5, Act::Stop { at: 64.0 * 128.0 / 8000.0 });
    g.add(6, Box::new(Gain), shape(1, 1, vec![fixed(1.0)]));
    g.connect(5, 0, 6, 0, false);
    g.connect(6, 0, DESTINATION, 0, false);
    for id in [5, 6] {
        g.node(id).unwrap().held = false;
    }
    hear(&mut g, 63);
    assert_eq!(g.len(), 4);
    hear(&mut g, 130);
    assert_eq!(g.len(), 2);
}

#[test]
fn channels_are_taken_apart_and_put_together() {
    let mut g = graph(2, 128);
    steady(&mut g, 5, 0.25);
    steady(&mut g, 6, 0.5);
    g.add(7, Box::new(Merger), Make { inputs: 2, outputs: 1, count: 1, mode: Mode::Explicit, speakers: true, params: vec![] });
    g.add(8, Box::new(Splitter), shape(1, 2, vec![]));
    g.add(9, Box::new(Merger), Make { inputs: 2, outputs: 1, count: 1, mode: Mode::Explicit, speakers: true, params: vec![] });
    for (from, out, to, at) in [(5, 0, 7, 0), (6, 0, 7, 1), (7, 0, 8, 0), (8, 0, 9, 1), (8, 1, 9, 0), (9, 0, DESTINATION, 0)] {
        g.connect(from, out, to, at, false);
    }
    let out = hear(&mut g, 1);
    assert_eq!((out[0][5], out[1][5]), (0.5, 0.25));
}

#[test]
fn tones_pass_filters_as_they_should() {
    let level = |freq: f32, proc: Box<dyn super::graph::Proc>, params: Vec<Param>| {
        let mut g = graph(1, 128);
        g.add(5, Box::new(Oscillator::new(5, Wave::usual(0, 8000.0))), shape(0, 1, vec![fixed(freq), fixed(0.0)]));
        g.act(5, NOW);
        g.add(6, proc, shape(1, 1, params));
        g.connect(5, 0, 6, 0, false);
        g.connect(6, 0, DESTINATION, 0, false);
        hear(&mut g, 30)[0][2000..].iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let low = || vec![fixed(500.0), fixed(0.0), fixed(0.0), fixed(0.0)];
    assert!(level(50.0, Box::new(Biquad::new(0)), low()) > 0.99);
    assert!(level(3500.0, Box::new(Biquad::new(0)), low()) < 0.02);
    // The mean of a frame and the one before.
    let mean = || Box::new(Iir::new(vec![1.0, 1.0], vec![2.0]));
    assert!(level(50.0, mean(), vec![]) > 0.99);
    assert!(level(3900.0, mean(), vec![]) < 0.05);
}

#[test]
fn sound_is_placed_between_two_sides_and_around_the_head() {
    let mut g = graph(2, 128);
    steady(&mut g, 5, 1.0);
    g.add(6, Box::new(Stereo), shape(1, 1, vec![fixed(-1.0)]));
    g.connect(5, 0, 6, 0, false);
    g.connect(6, 0, DESTINATION, 0, false);
    let out = hear(&mut g, 1);
    assert!((out[0][9] - 1.0).abs() < 1e-6 && out[1][9].abs() < 1e-6);
    g.disconnect(6, 0, DESTINATION, 0, false);
    let at = [2.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    g.add(7, Box::new(Panner::new()), Make { inputs: 1, outputs: 1, count: 2, mode: Mode::Clamped, speakers: true, params: at.map(fixed).into() });
    g.connect(5, 0, 7, 0, false);
    g.connect(7, 0, DESTINATION, 0, false);
    let out = hear(&mut g, 1);
    assert!(out[0][9].abs() < 1e-6 && (out[1][9] - 0.5).abs() < 1e-6);
    // The listener turns round.
    let now = g.cx.now();
    g.schedule(LISTENER, 5, Event::Set { v: 1.0, t: now }, now);
    let out = hear(&mut g, 1);
    assert!((out[0][9] - 0.5).abs() < 1e-6 && out[1][9].abs() < 1e-6);
    g.act(7, Act::Kind(1));
    g.add(8, Box::new(Oscillator::new(8, Wave::usual(0, 8000.0))), shape(0, 1, vec![fixed(2500.0), fixed(0.0)]));
    g.act(8, NOW);
    g.connect(8, 0, 7, 0, false);
    let out = hear(&mut g, 8);
    let loud = |c: &[f32]| c[512..].iter().fold(0.0f32, |m, v| m.max((v - 0.5).abs()));
    assert!(loud(&out[0]) > 1.5 * loud(&out[1]), "{} {}", loud(&out[0]), loud(&out[1]));
}

#[test]
fn a_curve_bends_what_goes_through_at_any_rate() {
    for over in 0..3 {
        let mut g = graph(1, 128);
        steady(&mut g, 5, 0.5);
        g.add(6, Box::new(Shaper::new()), shape(1, 1, vec![]));
        g.act(6, Act::Curve(Some([0.0, 0.0, 4.0].into())));
        g.act(6, Act::Oversample(over));
        g.connect(5, 0, 6, 0, false);
        g.connect(6, 0, DESTINATION, 0, false);
        let out = hear(&mut g, 8);
        assert!((out[0][1000] - 2.0).abs() < 1e-3, "{over}: {}", out[0][1000]);
    }
}

#[test]
fn a_script_is_asked_and_heard_two_of_its_blocks_later() {
    let mut g = graph(1, 128);
    steady(&mut g, 5, 1.0);
    g.add(6, Box::new(Script::new(6, 256, 1)), shape(1, 1, vec![]));
    g.connect(5, 0, 6, 0, false);
    g.connect(6, 0, DESTINATION, 0, false);
    let mut out = Vec::new();
    for _ in 0..8 {
        out.extend(hear(&mut g, 1).remove(0));
        for s in std::mem::take(&mut g.cx.said) {
            let Said::Script(6, _, got) = s else { panic!("{s:?}") };
            assert_eq!(got, [vec![1.0; 256]]);
            g.act(6, Act::Made(vec![vec![0.5; 256]]));
        }
    }
    assert!(out[..512].iter().all(|v| *v == 0.0) && out[512..].iter().all(|v| *v == 0.5));
}

#[test]
fn an_analyser_keeps_the_last_it_heard() {
    let mut g = graph(1, 128);
    let heard = Heard::new();
    steady(&mut g, 5, 0.5);
    g.add(6, Box::new(Analyser(heard.clone())), shape(1, 1, vec![]));
    g.connect(5, 0, 6, 0, false);
    hear(&mut g, 2);
    let last = heard.lock().unwrap().last(512);
    assert!(last[..256].iter().all(|v| *v == 0.0) && last[256..].iter().all(|v| *v == 0.5));
    assert_eq!(heard.lock().unwrap().last(4096).len(), 4096);
    hear(&mut g, 1);
    assert_eq!(heard.lock().unwrap().last(4096).iter().filter(|v| **v != 0.0).count(), 384);
}

#[test]
fn a_loud_sound_is_made_softer_and_a_soft_one_louder() {
    let level = |v: f32| {
        let mut g = graph(1, 128);
        steady(&mut g, 5, v);
        let told = Arc::default();
        g.add(6, Box::new(super::dynamics::Compressor::new(Arc::clone(&told))), shape(1, 1, [-24.0, 30.0, 12.0, 0.003, 0.25].map(fixed).into()));
        g.connect(5, 0, 6, 0, false);
        g.connect(6, 0, DESTINATION, 0, false);
        let out = hear(&mut g, 60);
        (out[0].last().unwrap() / v, f32::from_bits(told.load(std::sync::atomic::Ordering::Relaxed)))
    };
    let (soft, none) = level(0.01);
    let (loud, much) = level(1.0);
    assert!(soft > 1.5 && none > -1.0 && loud < soft / 1.9 && much < -5.0, "{soft} {none} {loud} {much}");
}

#[test]
fn sound_from_elsewhere_comes_at_the_rate_of_the_context() {
    let feed = Feed::new(4000.0, 1.0);
    feed.lock().unwrap().push(&[(0..200).map(|i| i as f32).collect()]);
    let mut g = graph(1, 128);
    g.add(5, Box::new(Stream::new(feed.clone(), 0)), shape(0, 1, vec![]));
    g.connect(5, 0, DESTINATION, 0, false);
    let out = hear(&mut g, 4).remove(0);
    assert!((0..256).all(|i| (out[i] - i as f32 / 2.0).abs() < 1e-4));
    assert!(out[384..].iter().all(|v| *v == 0.0), "it ran dry");
    // And back out again, no more than there is room for.
    let hub = Arc::new(Hub::new(8000.0));
    let sink = hub.tap();
    g.add(6, Box::new(Sink(hub)), shape(1, 0, vec![]));
    steady(&mut g, 7, 0.5);
    g.connect(7, 0, 6, 0, false);
    hear(&mut g, 40);
    assert_eq!(sink.lock().unwrap().len(), 4000, "who does not listen loses the oldest");
}
