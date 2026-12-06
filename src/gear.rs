//! Gear: weapons, armour and hats that pets wear.
//!
//! A pet has four gear slots ([`Equipment`]): a melee weapon, a ranged
//! weapon, armour and a hat. Every piece is a kind ([`GearKind`]) at one of
//! ten tiers; a tier is a palette swap of the same art (`gear/<kind>.png`
//! holds all ten side by side) and multiplies the piece's numbers by
//! [`tier_factor`].
//!
//! - **Weapons** share one cooldown and only one is in use at a time, but
//!   switching is instant: a pet shoots while it closes in and switches to
//!   its melee weapon (or its fists) once in reach. Each kind fights its own
//!   way ([`MeleeStyle`], [`ShotStyle`]).
//! - **Armour** takes a flat amount off every hit ([`Equipment::mitigate`]).
//! - **Hats** take a little off too, and each kind has a perk ([`Perk`]).
//!
//! Weapons and armour only show in the tower; hats show everywhere. Pets
//! wear them at the points in [`ANCHORS`]; the dog holds his weapons in his
//! mouth.
//!
//! In the game: take a piece in hand and click a pet, or drag it from the
//! inventory onto a pet, to put it on (whatever it replaces goes back to the
//! inventory). The selected pet's gear shows in the panel at the bottom left,
//! where it can be dragged off again.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::virtualpet::PetLook;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GearKind {
    Dagger,
    Spear,
    Sword,
    Hammer,
    Sling,
    Bow,
    Pistol,
    Minigun,
    Rocket,
    Mail,
    Chestplate,
    Cap,
    BrimHat,
    Glasses,
    Sunglasses,
    BucketHat,
    Beanie,
    Baubles,
    Ribbon,
    Crown,
}

/// Where a piece is worn. The order is the equipment panel's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GearSlot {
    Melee,
    Ranged,
    Armour,
    Hat,
}

impl GearSlot {
    pub const ALL: [GearSlot; 4] = [GearSlot::Melee, GearSlot::Ranged, GearSlot::Armour, GearSlot::Hat];

    pub fn name(self) -> &'static str {
        match self {
            GearSlot::Melee => "Melee weapon",
            GearSlot::Ranged => "Ranged weapon",
            GearSlot::Armour => "Armour",
            GearSlot::Hat => "Hat",
        }
    }

    /// The faint outline in an empty panel slot.
    pub fn ghost(self) -> (&'static str, Vec2) {
        match self {
            GearSlot::Melee => ("gear/ghost_melee.png", Vec2::new(25.0, 9.0)),
            GearSlot::Ranged => ("gear/ghost_ranged.png", Vec2::new(16.0, 11.0)),
            GearSlot::Armour => ("gear/ghost_armour.png", Vec2::new(17.0, 17.0)),
            GearSlot::Hat => ("gear/ghost_hat.png", Vec2::new(21.0, 9.0)),
        }
    }
}

/// The ten tiers' names, weakest first.
pub const TIER_NAMES: [&str; 10] =
    ["Rusty", "Iron", "Steel", "Verdant", "Azure", "Royal", "Crimson", "Gilded", "Crystal", "Void"];
pub const TIERS: u8 = 10;

/// Each tier's colour (its mid shade), for text.
pub const TIER_COLORS: [[u8; 3]; 10] = [
    [206, 150, 104],
    [200, 200, 206],
    [236, 242, 250],
    [160, 226, 136],
    [150, 204, 255],
    [210, 160, 246],
    [255, 138, 138],
    [255, 236, 128],
    [190, 255, 250],
    [170, 140, 210],
];

/// How much stronger each tier is than the first.
pub fn tier_factor(tier: u8) -> f32 {
    1.45f32.powi(tier.clamp(1, TIERS) as i32 - 1)
}

/// How a melee weapon lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeleeStyle {
    /// One enemy.
    Single,
    /// One enemy, jabbed quickly: a dagger.
    Stab,
    /// Every enemy in reach on the target's side.
    Cleave,
    /// The target and anything in a line behind it.
    Pierce,
    /// Everything around the target, knocked back and dazed.
    Slam,
}

/// A melee weapon's numbers (before its tier).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Melee {
    /// Times the pet's own damage.
    pub mult: f32,
    pub cooldown: f32,
    /// Extra reach, px.
    pub reach: f32,
    pub style: MeleeStyle,
}

/// Bare hands.
pub const FISTS: Melee = Melee { mult: 1.0, cooldown: 0.8, reach: 0.0, style: MeleeStyle::Single };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotStyle {
    Rock,
    Arrow,
    Bullet,
    Rocket,
}

impl ShotStyle {
    pub fn art(self) -> &'static str {
        match self {
            ShotStyle::Rock => "gear/shot_rock.png",
            ShotStyle::Arrow => "gear/shot_arrow.png",
            ShotStyle::Bullet => "gear/shot_bullet.png",
            ShotStyle::Rocket => "gear/shot_rocket.png",
        }
    }
}

/// A ranged weapon's numbers (before its tier).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ranged {
    pub mult: f32,
    pub cooldown: f32,
    /// How far it reaches, px.
    pub range: f32,
    /// Projectile speed, px/s.
    pub speed: f32,
    pub style: ShotStyle,
    /// Enemies a shot goes through before stopping.
    pub pierce: u32,
    /// Blast radius, for shots that explode.
    pub blast: f32,
    /// Random aim error either way, radians.
    pub spread: f32,
}

/// A hat's perk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Perk {
    /// Shorter weapon cooldowns.
    AttackSpeed,
    /// More gold from treadmills.
    Gold,
    RangedDamage,
    /// A chance of double damage.
    Crit,
    /// Enemies drop gear more often.
    Loot,
    /// Attacks cost less energy.
    Thrift,
    /// Health back over time in the tower.
    Regen,
    MeleeDamage,
    Xp,
}

impl GearKind {
    pub const ALL: [GearKind; 20] = [
        GearKind::Dagger,
        GearKind::Spear,
        GearKind::Sword,
        GearKind::Hammer,
        GearKind::Sling,
        GearKind::Bow,
        GearKind::Pistol,
        GearKind::Minigun,
        GearKind::Rocket,
        GearKind::Mail,
        GearKind::Chestplate,
        GearKind::Cap,
        GearKind::BrimHat,
        GearKind::Glasses,
        GearKind::Sunglasses,
        GearKind::BucketHat,
        GearKind::Beanie,
        GearKind::Baubles,
        GearKind::Ribbon,
        GearKind::Crown,
    ];

    pub fn slot(self) -> GearSlot {
        use GearKind::*;
        match self {
            Dagger | Spear | Sword | Hammer => GearSlot::Melee,
            Sling | Bow | Pistol | Minigun | Rocket => GearSlot::Ranged,
            Mail | Chestplate => GearSlot::Armour,
            Cap | BrimHat | Glasses | Sunglasses | BucketHat | Beanie | Baubles | Ribbon | Crown => GearSlot::Hat,
        }
    }

    pub fn name(self) -> &'static str {
        use GearKind::*;
        match self {
            Dagger => "Dagger",
            Spear => "Spear",
            Sword => "Sword",
            Hammer => "Hammer",
            Sling => "Slingshot",
            Bow => "Bow",
            Pistol => "Pistol",
            Minigun => "Minigun",
            Rocket => "Rocket Launcher",
            Mail => "Mail",
            Chestplate => "Chestplate",
            Cap => "Cap",
            BrimHat => "Brimmed Hat",
            Glasses => "Glasses",
            Sunglasses => "Sunglasses",
            BucketHat => "Bucket Hat",
            Beanie => "Beanie",
            Baubles => "Hair Baubles",
            Ribbon => "Ribbon",
            Crown => "Crown",
        }
    }

    /// The sheet of its ten tiers, and the size of one.
    pub fn art(self) -> (&'static str, UVec2) {
        use GearKind::*;
        match self {
            Dagger => ("gear/dagger.png", UVec2::new(15, 9)),
            Sword => ("gear/sword.png", UVec2::new(25, 9)),
            Spear => ("gear/spear.png", UVec2::new(32, 9)),
            Hammer => ("gear/hammer.png", UVec2::new(20, 13)),
            Sling => ("gear/sling.png", UVec2::new(14, 13)),
            Bow => ("gear/bow.png", UVec2::new(11, 23)),
            Pistol => ("gear/pistol.png", UVec2::new(16, 11)),
            Minigun => ("gear/minigun.png", UVec2::new(26, 13)),
            Rocket => ("gear/rocket.png", UVec2::new(28, 11)),
            Mail => ("gear/mail.png", UVec2::new(17, 17)),
            Chestplate => ("gear/chestplate.png", UVec2::new(17, 17)),
            Cap => ("gear/cap.png", UVec2::new(21, 9)),
            BrimHat => ("gear/brimhat.png", UVec2::new(25, 10)),
            BucketHat => ("gear/bucket.png", UVec2::new(21, 10)),
            Beanie => ("gear/beanie.png", UVec2::new(19, 12)),
            Glasses => ("gear/glasses.png", UVec2::new(17, 6)),
            Sunglasses => ("gear/sunglasses.png", UVec2::new(17, 6)),
            Baubles => ("gear/baubles.png", UVec2::new(27, 7)),
            Ribbon => ("gear/ribbon.png", UVec2::new(14, 9)),
            Crown => ("gear/crown.png", UVec2::new(15, 9)),
        }
    }

    /// Armour: its overlays for a pet look (tiers across, frames down).
    pub fn overlay(self, look: PetLook) -> Option<&'static str> {
        use PetLook::*;
        Some(match (self, look) {
            (GearKind::Mail, Girl) => "gear/mail_girl.png",
            (GearKind::Mail, Bob) => "gear/mail_bob.png",
            (GearKind::Mail, Scruffy) => "gear/mail_scruffy.png",
            (GearKind::Mail, Retriever) => "gear/mail_retriever.png",
            (GearKind::Chestplate, Girl) => "gear/chestplate_girl.png",
            (GearKind::Chestplate, Bob) => "gear/chestplate_bob.png",
            (GearKind::Chestplate, Scruffy) => "gear/chestplate_scruffy.png",
            (GearKind::Chestplate, Retriever) => "gear/chestplate_retriever.png",
            _ => return None,
        })
    }

    /// Weapons: the pixel (from the art's top-left) that's held.
    pub fn grip(self) -> Vec2 {
        use GearKind::*;
        match self {
            Dagger => Vec2::new(3.0, 4.0),
            Sword => Vec2::new(4.0, 4.0),
            Spear => Vec2::new(10.0, 4.0),
            Hammer => Vec2::new(3.0, 6.0),
            Sling => Vec2::new(3.0, 6.0),
            Bow => Vec2::new(8.0, 11.0),
            Pistol => Vec2::new(5.0, 7.0),
            Minigun => Vec2::new(6.0, 9.0),
            Rocket => Vec2::new(11.0, 8.0),
            _ => Vec2::ZERO,
        }
    }

    pub fn melee(self) -> Option<Melee> {
        let m = |mult, cooldown, reach, style| Some(Melee { mult, cooldown, reach, style });
        match self {
            GearKind::Dagger => m(0.75, 0.4, 0.0, MeleeStyle::Stab),
            GearKind::Sword => m(1.25, 0.75, 4.0, MeleeStyle::Cleave),
            GearKind::Spear => m(1.3, 0.95, 16.0, MeleeStyle::Pierce),
            GearKind::Hammer => m(2.6, 1.5, 2.0, MeleeStyle::Slam),
            _ => None,
        }
    }

    pub fn ranged(self) -> Option<Ranged> {
        let r = |mult, cooldown, range, speed, style, pierce, blast, spread| {
            Some(Ranged { mult, cooldown, range, speed, style, pierce, blast, spread })
        };
        match self {
            GearKind::Sling => r(0.7, 1.0, 100.0, 150.0, ShotStyle::Rock, 0, 0.0, 0.05),
            GearKind::Bow => r(1.2, 1.1, 150.0, 230.0, ShotStyle::Arrow, 1, 0.0, 0.0),
            GearKind::Pistol => r(0.6, 0.45, 120.0, 300.0, ShotStyle::Bullet, 0, 0.0, 0.04),
            GearKind::Minigun => r(0.13, 0.1, 110.0, 320.0, ShotStyle::Bullet, 0, 0.0, 0.15),
            GearKind::Rocket => r(2.4, 2.4, 160.0, 120.0, ShotStyle::Rocket, 0, 30.0, 0.0),
            _ => None,
        }
    }

    /// Damage taken off every hit, before its tier.
    fn block(self) -> f32 {
        match self.slot() {
            GearSlot::Armour if self == GearKind::Mail => 1.5,
            GearSlot::Armour => 3.0,
            GearSlot::Hat => 0.5,
            _ => 0.0,
        }
    }

    pub fn perk(self) -> Option<Perk> {
        use GearKind::*;
        Some(match self {
            Cap => Perk::AttackSpeed,
            BrimHat => Perk::Gold,
            Glasses => Perk::RangedDamage,
            Sunglasses => Perk::Crit,
            BucketHat => Perk::Loot,
            Beanie => Perk::Thrift,
            Baubles => Perk::Regen,
            Ribbon => Perk::MeleeDamage,
            Crown => Perk::Xp,
            _ => return None,
        })
    }

    /// Hats: where on the head it goes, and the point of the art put there.
    pub fn fit(self) -> Option<HatFit> {
        use GearKind::*;
        let on_head = |sink: f32, ahead: f32| HatFit { at: HeadPoint::Top, offset: Vec2::new(ahead, -sink), anchor: Vec2::new(0.0, -0.5) };
        let on_eyes = |dy: f32| HatFit { at: HeadPoint::Eyes, offset: Vec2::new(0.0, dy), anchor: Vec2::ZERO };
        Some(match self {
            Cap => on_head(5.0, 1.0),
            BrimHat => on_head(4.0, 0.0),
            BucketHat => on_head(5.0, 0.0),
            Beanie => on_head(6.0, 0.0),
            Crown => on_head(1.0, 0.0),
            Glasses | Sunglasses => on_eyes(0.0),
            // A pair, one each side of the head, at the ears.
            Baubles => on_eyes(-2.0),
            // On top of the head, toward the back.
            Ribbon => HatFit { at: HeadPoint::Top, offset: Vec2::new(-6.0, -2.0), anchor: Vec2::ZERO },
            _ => return None,
        })
    }
}

/// Where a hat sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HatFit {
    pub at: HeadPoint,
    /// From that point (facing right), px.
    pub offset: Vec2,
    /// The art's point put there, as a sprite anchor.
    pub anchor: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadPoint {
    Top,
    Eyes,
}

/// One piece of gear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Gear {
    pub kind: GearKind,
    /// 1 to [`TIERS`].
    pub tier: u8,
}

impl Gear {
    pub fn new(kind: GearKind, tier: u8) -> Self {
        Self { kind, tier: tier.clamp(1, TIERS) }
    }

    pub fn name(self) -> String {
        format!("{} {}", TIER_NAMES[self.tier_index()], self.kind.name())
    }

    pub fn tier_index(self) -> usize {
        (self.tier.clamp(1, TIERS) - 1) as usize
    }

    pub fn color(self) -> Color {
        let [r, g, b] = TIER_COLORS[self.tier_index()];
        Color::srgb_u8(r, g, b)
    }

    pub fn icon(self) -> crate::inventory::Icon {
        let (path, size) = self.kind.art();
        crate::inventory::Icon { path, size: size.as_vec2(), rect: Some(self.rect()) }
    }

    /// Its tier's cell in its sheet.
    pub fn rect(self) -> Rect {
        let size = self.kind.art().1.as_vec2();
        let x = self.tier_index() as f32 * size.x;
        Rect::new(x, 0.0, x + size.x, size.y)
    }

    pub fn block(self) -> f32 {
        self.kind.block() * tier_factor(self.tier)
    }

    /// Its perk's strength: a fraction (0.15 is 15%), or for regen the share
    /// of max health back per second.
    pub fn perk_value(self) -> f32 {
        let t = (self.tier.clamp(1, TIERS) - 1) as f32;
        match self.kind.perk() {
            Some(Perk::AttackSpeed) => 0.10 + 0.01 * t,
            Some(Perk::Gold | Perk::RangedDamage | Perk::MeleeDamage) => 0.15 + 0.03 * t,
            Some(Perk::Crit) => 0.08 + 0.01 * t,
            Some(Perk::Loot) => 0.5 + 0.1 * t,
            Some(Perk::Thrift) => 0.2 + 0.02 * t,
            Some(Perk::Regen) => 0.005 + 0.001 * t,
            Some(Perk::Xp) => 0.2 + 0.04 * t,
            None => 0.0,
        }
    }

    /// A line on what it does, for tooltips.
    pub fn describe(self) -> String {
        let tf = tier_factor(self.tier);
        let pct = |v: f32| (v * 100.0).round();
        if let Some(m) = self.kind.melee() {
            let how = match m.style {
                MeleeStyle::Stab => "quick stabs, one at a time",
                MeleeStyle::Single => "one at a time",
                MeleeStyle::Cleave => "hits all in reach",
                MeleeStyle::Pierce => "long reach, runs through",
                MeleeStyle::Slam => "slow, slams all around",
            };
            return format!("Melee · {:.1}x damage · {how}", m.mult * tf);
        }
        if let Some(r) = self.kind.ranged() {
            let how = match self.kind {
                GearKind::Sling => "lobs stones",
                GearKind::Bow => "long range, arrows pierce",
                GearKind::Pistol => "quick shots",
                GearKind::Minigun => "a hail of bullets",
                _ => "explodes",
            };
            return format!("Ranged · {:.1}x damage · {how}", r.mult * tf);
        }
        let block = self.block();
        let block = if block < 10.0 { format!("{block:.1}") } else { format!("{block:.0}") };
        match self.kind.perk() {
            None => format!("Armour · blocks {block} per hit"),
            Some(perk) => {
                let v = self.perk_value();
                let what = match perk {
                    Perk::AttackSpeed => format!("{}% faster attacks", pct(v)),
                    Perk::Gold => format!("+{}% treadmill gold", pct(v)),
                    Perk::RangedDamage => format!("+{}% ranged damage", pct(v)),
                    Perk::Crit => format!("{}% critical hits", pct(v)),
                    Perk::Loot => format!("+{}% gear drops", pct(v)),
                    Perk::Thrift => format!("attacks cost {}% less", pct(v)),
                    Perk::Regen => format!("heals {:.1}%/s in the tower", v * 100.0),
                    Perk::MeleeDamage => format!("+{}% melee damage", pct(v)),
                    Perk::Xp => format!("+{}% XP", pct(v)),
                };
                format!("Hat · blocks {block} · {what}")
            }
        }
    }
}

/// What a pet's wearing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Equipment {
    #[serde(default)]
    pub melee: Option<Gear>,
    #[serde(default)]
    pub ranged: Option<Gear>,
    #[serde(default)]
    pub armour: Option<Gear>,
    #[serde(default)]
    pub hat: Option<Gear>,
}

/// Hits always get this share through, however much is blocked.
const LEAST_DAMAGE: f32 = 0.1;

impl Equipment {
    pub fn get(&self, slot: GearSlot) -> Option<Gear> {
        match slot {
            GearSlot::Melee => self.melee,
            GearSlot::Ranged => self.ranged,
            GearSlot::Armour => self.armour,
            GearSlot::Hat => self.hat,
        }
    }

    /// Puts `gear` in `slot` (or empties it), returning what was there.
    pub fn set(&mut self, slot: GearSlot, gear: Option<Gear>) -> Option<Gear> {
        let place = match slot {
            GearSlot::Melee => &mut self.melee,
            GearSlot::Ranged => &mut self.ranged,
            GearSlot::Armour => &mut self.armour,
            GearSlot::Hat => &mut self.hat,
        };
        std::mem::replace(place, gear)
    }

    /// Puts `gear` on in its slot, returning what it replaces.
    pub fn equip(&mut self, gear: Gear) -> Option<Gear> {
        self.set(gear.kind.slot(), Some(gear))
    }

    /// The melee weapon in use (fists without one), its multiplier
    /// including the tier.
    pub fn melee(&self) -> Melee {
        match self.melee.and_then(|g| g.kind.melee().map(|m| (g, m))) {
            Some((g, m)) => Melee { mult: m.mult * tier_factor(g.tier), ..m },
            None => FISTS,
        }
    }

    /// The ranged weapon, if any, its multiplier including the tier.
    pub fn ranged(&self) -> Option<Ranged> {
        let g = self.ranged?;
        let r = g.kind.ranged()?;
        Some(Ranged { mult: r.mult * tier_factor(g.tier), ..r })
    }

    /// The hat's perk strength, if it has that perk.
    pub fn perk(&self, perk: Perk) -> f32 {
        self.hat.filter(|h| h.kind.perk() == Some(perk)).map_or(0.0, |h| h.perk_value())
    }

    /// Damage taken off each hit by the armour and the hat.
    pub fn block(&self) -> f32 {
        self.armour.map_or(0.0, Gear::block) + self.hat.map_or(0.0, Gear::block)
    }

    /// What a hit of `damage` does after blocking.
    pub fn mitigate(&self, damage: f32) -> f32 {
        (damage - self.block()).max(damage * LEAST_DAMAGE)
    }
}

/// A gear drop: tier from the floor (a tier per ten floors, sometimes one
/// either side), any kind. `roll` gives numbers in 0..1.
pub fn loot(floor: u32, mut roll: impl FnMut() -> f32) -> Gear {
    let base = 1 + (floor.max(1) - 1) / 10;
    let r = roll();
    let tier = if r < 0.15 {
        base.saturating_sub(1)
    } else if r > 0.85 {
        base + 1
    } else {
        base
    };
    let kind = GearKind::ALL[((roll() * GearKind::ALL.len() as f32) as usize).min(GearKind::ALL.len() - 1)];
    Gear::new(kind, tier.clamp(1, TIERS as u32) as u8)
}

const fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// Where gear goes on each look ([`PetLook::SEQUENCE`] order) in each frame
/// (idle 1, idle 2, walk 1, walk 2): the top of the head, between the eyes,
/// and the weapon hand (the dog's mouth). Offsets from the sprite's
/// bottom-centre, facing right, measured from the art. The weapon hand is the
/// one on the left of the sprite, the hand that swings forward mid-stride
/// (walk 1), so the weapon stays in one hand throughout.
pub const ANCHORS: [[[Vec2; 3]; 4]; 4] = [
    // girl
    [
        [v(-0.5, 51.0), v(-0.5, 40.0), v(-9.2, 16.3)],
        [v(-0.5, 50.0), v(-0.5, 39.0), v(-9.2, 15.3)],
        [v(-0.5, 52.0), v(-0.5, 41.0), v(-2.1, 15.0)],
        [v(0.5, 50.0), v(0.5, 39.0), v(-10.7, 16.6)],
    ],
    // bob
    [
        [v(-0.5, 51.0), v(-0.5, 40.0), v(-9.2, 16.3)],
        [v(-0.5, 50.0), v(-0.5, 39.0), v(-9.2, 15.3)],
        [v(-0.5, 52.0), v(-0.5, 41.0), v(-2.1, 15.0)],
        [v(0.5, 50.0), v(0.5, 39.0), v(-10.7, 16.6)],
    ],
    // scruffy
    [
        [v(1.0, 52.0), v(1.0, 41.0), v(-9.2, 16.3)],
        [v(1.0, 51.0), v(1.0, 40.0), v(-9.2, 15.3)],
        [v(1.0, 53.0), v(1.0, 42.0), v(-1.1, 15.9)],
        [v(2.0, 51.0), v(2.0, 40.0), v(-10.7, 16.6)],
    ],
    // retriever
    [
        [v(9.0, 25.0), v(11.0, 23.0), v(13.5, 16.0)],
        [v(9.0, 24.0), v(11.0, 22.0), v(13.5, 15.0)],
        [v(9.0, 25.0), v(11.0, 23.0), v(13.5, 16.0)],
        [v(9.0, 25.0), v(11.0, 23.0), v(13.5, 16.0)],
    ],
];

/// The size of a cell in a look's armour overlays: its largest frame.
pub fn overlay_cell(look: PetLook) -> Vec2 {
    match look {
        PetLook::Girl | PetLook::Bob => Vec2::new(27.0, 55.0),
        PetLook::Scruffy => Vec2::new(31.0, 58.0),
        PetLook::Retriever => Vec2::new(39.0, 28.0),
    }
}

pub fn look_index(look: PetLook) -> usize {
    PetLook::SEQUENCE.iter().position(|l| *l == look).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_slot_and_the_slot_its_numbers() {
        for kind in GearKind::ALL {
            match kind.slot() {
                GearSlot::Melee => assert!(kind.melee().is_some(), "{kind:?}"),
                GearSlot::Ranged => assert!(kind.ranged().is_some(), "{kind:?}"),
                GearSlot::Armour => assert!(kind.block() > 0.0 && kind.perk().is_none(), "{kind:?}"),
                GearSlot::Hat => assert!(kind.perk().is_some() && kind.fit().is_some(), "{kind:?}"),
            }
        }
        let counts = GearSlot::ALL.map(|s| GearKind::ALL.iter().filter(|k| k.slot() == s).count());
        assert_eq!(counts, [4, 5, 2, 9]);
    }

    #[test]
    fn tiers_are_named_and_stronger() {
        let low = Gear::new(GearKind::Sword, 1);
        let high = Gear::new(GearKind::Sword, 10);
        assert_eq!(low.name(), "Rusty Sword");
        assert_eq!(high.name(), "Void Sword");
        assert_eq!(Gear::new(GearKind::Sword, 99).tier, 10);
        let mut eq = Equipment::default();
        eq.equip(low);
        let weak = eq.melee().mult;
        eq.equip(high);
        assert!(eq.melee().mult > weak * 20.0);
        assert_eq!(high.rect(), Rect::new(225.0, 0.0, 250.0, 9.0));
    }

    #[test]
    fn equipping_swaps_out_the_old_piece() {
        let mut eq = Equipment::default();
        assert_eq!(eq.melee(), FISTS);
        assert_eq!(eq.equip(Gear::new(GearKind::Dagger, 1)), None);
        assert_eq!(eq.equip(Gear::new(GearKind::Hammer, 2)), Some(Gear::new(GearKind::Dagger, 1)));
        assert_eq!(eq.melee().style, MeleeStyle::Slam);
        assert_eq!(eq.equip(Gear::new(GearKind::Bow, 1)), None);
        assert!(eq.ranged().is_some() && eq.melee.is_some());
    }

    #[test]
    fn armour_blocks_a_flat_amount_but_never_everything() {
        let mut eq = Equipment::default();
        assert_eq!(eq.mitigate(10.0), 10.0);
        eq.equip(Gear::new(GearKind::Chestplate, 1));
        assert_eq!(eq.mitigate(10.0), 7.0);
        eq.equip(Gear::new(GearKind::Cap, 1));
        assert_eq!(eq.mitigate(10.0), 6.5);
        assert_eq!(eq.mitigate(2.0), 0.2);
        assert!(Gear::new(GearKind::Mail, 1).block() < Gear::new(GearKind::Chestplate, 1).block());
    }

    #[test]
    fn hats_have_perks() {
        let mut eq = Equipment::default();
        assert_eq!(eq.perk(Perk::Xp), 0.0);
        eq.equip(Gear::new(GearKind::Crown, 1));
        assert!((eq.perk(Perk::Xp) - 0.2).abs() < 1e-6);
        assert_eq!(eq.perk(Perk::Gold), 0.0);
        assert!(Gear::new(GearKind::Crown, 10).perk_value() > 0.5);
        assert_eq!(Gear::new(GearKind::Beanie, 1).describe(), "Hat · blocks 0.5 · attacks cost 20% less");
    }

    #[test]
    fn gear_is_saved_with_its_pet_and_old_saves_have_none() {
        let mut pet = crate::virtualpet::VirtualPet::new("A", PetLook::Retriever);
        pet.gear.equip(Gear::new(GearKind::Rocket, 7));
        pet.gear.equip(Gear::new(GearKind::Ribbon, 2));
        let text = ron::to_string(&pet).unwrap();
        let back: crate::virtualpet::VirtualPet = ron::from_str(&text).unwrap();
        assert_eq!(back.gear, pet.gear);
        let old = r#"(name: "B", age: 1.0, health: 50.0, happiness: 50.0)"#;
        let old: crate::virtualpet::VirtualPet = ron::from_str(old).unwrap();
        assert_eq!(old.gear, Equipment::default());
    }

    #[test]
    fn every_look_has_anchors_and_armour_overlays_fit() {
        for look in PetLook::SEQUENCE {
            let cell = overlay_cell(look);
            for kind in [GearKind::Mail, GearKind::Chestplate] {
                assert!(kind.overlay(look).is_some());
            }
            for frame in ANCHORS[look_index(look)] {
                for p in frame {
                    assert!(p.x.abs() < cell.x / 2.0 + 4.0 && p.y > 0.0 && p.y <= cell.y, "{look:?} {p}");
                }
            }
        }
    }

    #[test]
    fn loot_tiers_follow_the_floor() {
        let mid = || 0.5;
        assert_eq!(loot(1, mid).tier, 1);
        assert_eq!(loot(10, mid).tier, 1);
        assert_eq!(loot(11, mid).tier, 2);
        assert_eq!(loot(100, mid).tier, 10);
        assert_eq!(loot(100, || 0.99).tier, 10);
        assert_eq!(loot(1, || 0.0).tier, 1);
        assert_eq!(loot(35, || 0.9).tier, 5);
    }
}
