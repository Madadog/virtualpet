//! Free-form room packing. Rooms are rectangular nodes joined by bidirectional
//! door links; the solver nudges them so linked doors sit close together while
//! no two room rectangles (grown by a margin) overlap. It is deterministic —
//! fixed iteration order, no randomness — so the same inputs always produce the
//! same layout, which is what lets saved room positions stay meaningful.

use bevy::prelude::*;
use std::collections::HashMap;

use crate::room::RoomId;

/// A room as the solver sees it: a rectangle (`half_size`) with a mutable centre.
pub struct LayoutNode {
    pub id: RoomId,
    pub half_size: Vec2,
    pub center: Vec2,
}

/// A door link: the two `(room, local anchor)` endpoints the solver tries to
/// bring together.
pub struct LayoutLink {
    pub a: RoomId,
    pub a_anchor: Vec2,
    pub b: RoomId,
    pub b_anchor: Vec2,
}

/// Relaxes `nodes` in place. `margin` is the gap kept between rooms; `iterations`
/// trades runtime for convergence.
pub fn solve(nodes: &mut [LayoutNode], links: &[LayoutLink], margin: f32, iterations: usize) {
    let index: HashMap<RoomId, usize> =
        nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();

    // Spring stiffness and overlap-resolution fraction, per step. Both small so
    // the two forces settle into a balance rather than oscillating.
    const SPRING: f32 = 0.05;
    const SEPARATION: f32 = 0.5;

    for _ in 0..iterations {
        let mut disp = vec![Vec2::ZERO; nodes.len()];

        // Door springs: pull each link's two anchors toward coincidence.
        for link in links {
            let (Some(&ia), Some(&ib)) = (index.get(&link.a), index.get(&link.b)) else {
                continue;
            };
            let aw = nodes[ia].center + link.a_anchor;
            let bw = nodes[ib].center + link.b_anchor;
            let pull = (bw - aw) * SPRING;
            disp[ia] += pull;
            disp[ib] -= pull;
        }

        // Separation: push apart any pair of rooms whose margin-grown rectangles
        // overlap, along the axis of least penetration.
        for i in 0..nodes.len() {
            for j in (i + 1)..nodes.len() {
                if let Some(push) = overlap_push(&nodes[i], &nodes[j], margin) {
                    disp[i] -= push * SEPARATION;
                    disp[j] += push * SEPARATION;
                }
            }
        }

        for (n, d) in nodes.iter_mut().zip(disp) {
            n.center += d;
        }
    }
}

/// If `a` and `b` (each grown by `margin`) overlap, returns the vector to move
/// `b` by — and `a` by its negation — to just separate them along the shallower
/// axis; otherwise `None`.
fn overlap_push(a: &LayoutNode, b: &LayoutNode, margin: f32) -> Option<Vec2> {
    let combined = a.half_size + b.half_size + Vec2::splat(margin);
    let delta = b.center - a.center;
    let overlap = combined - delta.abs();
    if overlap.x <= 0.0 || overlap.y <= 0.0 {
        return None;
    }
    if overlap.x < overlap.y {
        let dir = if delta.x >= 0.0 { 1.0 } else { -1.0 };
        Some(Vec2::new(overlap.x * dir, 0.0))
    } else {
        let dir = if delta.y >= 0.0 { 1.0 } else { -1.0 };
        Some(Vec2::new(0.0, overlap.y * dir))
    }
}
