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

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, x: f32, y: f32) -> LayoutNode {
        LayoutNode {
            id: RoomId(id),
            half_size: Vec2::splat(50.0), // 100x100 rooms
            center: Vec2::new(x, y),
        }
    }

    #[test]
    fn separates_overlapping_rooms() {
        let mut nodes = vec![node(0, 0.0, 0.0), node(1, 10.0, 0.0)];
        solve(&mut nodes, &[], 8.0, 600);
        // Two 100x100 rooms grown by an 8px margin must end up apart on some axis.
        let d = (nodes[0].center - nodes[1].center).abs();
        assert!(d.x + 1.0 >= 108.0 || d.y + 1.0 >= 108.0, "still overlapping: {d:?}");
    }

    #[test]
    fn pulls_linked_doors_close() {
        let mut nodes = vec![node(0, 0.0, 0.0), node(1, 400.0, 0.0)];
        let links = [LayoutLink {
            a: RoomId(0),
            a_anchor: Vec2::new(50.0, 0.0),
            b: RoomId(1),
            b_anchor: Vec2::new(-50.0, 0.0),
        }];
        solve(&mut nodes, &links, 8.0, 600);
        let aw = nodes[0].center + Vec2::new(50.0, 0.0);
        let bw = nodes[1].center + Vec2::new(-50.0, 0.0);
        // The linked doors should be pulled together (was 400 apart), not overlap.
        assert!((aw - bw).length() < 60.0, "doors not close: {}", (aw - bw).length());
        let d = (nodes[0].center - nodes[1].center).abs();
        assert!(d.x + 1.0 >= 108.0, "rooms overlap: {d:?}");
    }

    #[test]
    fn is_deterministic() {
        let make = || vec![node(0, 0.0, 0.0), node(1, 30.0, 10.0), node(2, -20.0, 40.0)];
        let links = [LayoutLink {
            a: RoomId(0),
            a_anchor: Vec2::ZERO,
            b: RoomId(1),
            b_anchor: Vec2::ZERO,
        }];
        let mut a = make();
        let mut b = make();
        solve(&mut a, &links, 8.0, 300);
        solve(&mut b, &links, 8.0, 300);
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.center, y.center);
        }
    }
}
