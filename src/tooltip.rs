//! Where tooltips go.

use bevy::math::Vec2;

/// Space left between the cursor's tip and a tooltip's corner.
const GAP: f32 = 4.0;
/// Room for the cursor's own arrow when a tooltip has to sit below it.
const CURSOR: Vec2 = Vec2::new(12.0, 18.0);

/// Top-left corner (screen px) for a tooltip of `size`: its bottom-right
/// corner at the cursor, so it never hides what's under the pointer. Near the
/// window's left or top edge it moves to the cursor's other side, and it's
/// kept on screen.
pub fn place(cursor: Vec2, size: Vec2, screen: Vec2) -> Vec2 {
    let mut at = cursor - size - GAP;
    if at.x < 0.0 {
        at.x = cursor.x + CURSOR.x;
    }
    if at.y < 0.0 {
        at.y = cursor.y + CURSOR.y;
    }
    at.clamp(Vec2::ZERO, (screen - size).max(Vec2::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Vec2 = Vec2::new(640.0, 480.0);

    #[test]
    fn sits_up_and_left_of_the_cursor() {
        let at = place(Vec2::new(300.0, 300.0), Vec2::new(100.0, 40.0), SCREEN);
        assert_eq!(at + Vec2::new(100.0, 40.0), Vec2::new(300.0 - GAP, 300.0 - GAP));
    }

    #[test]
    fn moves_aside_near_the_top_left() {
        let at = place(Vec2::new(20.0, 10.0), Vec2::new(100.0, 40.0), SCREEN);
        assert!(at.x > 20.0 && at.y > 10.0, "{at}");
    }
}
