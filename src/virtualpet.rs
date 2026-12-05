//! A pet's identity and stats.
//!
//! Every stat runs from 0 to [`STAT_MAX`]:
//! - **Energy** drains over time, faster while running on a treadmill, and is
//!   restored by eating. A pet low on energy goes looking for food (see
//!   [`crate::behavior`]); one with none left can't run.
//! - **Health** falls while a pet has no energy at all and slowly recovers
//!   while it is well fed. A pet in poor health won't run either.
//! - **Happiness** fades slowly, faster while running (except for Biscuit, who
//!   loves it) or tired, grows while a well-fed, healthy pet rests, and gets
//!   a boost from every bite of food.
//!
//! Fighting in the tower earns **XP**; enough of it raises the pet's
//! **level**, which raises its damage and the most health and energy it can
//! have ([`VirtualPet::max_health`], [`VirtualPet::max_energy`]). Happiness
//! always runs to [`STAT_MAX`].

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::gear::Equipment;

pub const STAT_MAX: f32 = 100.0;

/// Max health and energy gained per level past the first.
const HEALTH_PER_LEVEL: f32 = 12.0;
const ENERGY_PER_LEVEL: f32 = 6.0;
/// A level-1 pet's damage per hit, and how much more each level deals.
const BASE_DAMAGE: f32 = 6.0;
const DAMAGE_GROWTH: f32 = 1.12;

/// Energy lost per second just by being awake, and extra per second running.
const ENERGY_DRAIN: f32 = 0.06;
const RUN_DRAIN: f32 = 1.0;
/// Energy and happiness one unit of food gives.
pub const ENERGY_PER_FOOD: f32 = 12.5;
const HAPPY_PER_FOOD: f32 = 3.0;
/// Health lost per second with no energy, and regained per second while the
/// pet has more than [`WELL_FED`] energy.
const STARVING: f32 = 0.25;
const HEALING: f32 = 0.25;
const WELL_FED: f32 = 50.0;
/// Happiness: steady fade, extra while running and while tired, and a gain
/// while resting content.
const HAPPY_FADE: f32 = 0.12;
const HAPPY_RUN: f32 = 0.2;
/// What running does for Biscuit instead: he loves it.
const HAPPY_RUN_DOG: f32 = 0.4;
/// Below this Tama can't be bothered with treadmills.
const TAMA_RUN_MOOD: f32 = 50.0;
const HAPPY_TIRED: f32 = 0.4;
const HAPPY_REST: f32 = 0.15;
const TIRED: f32 = 25.0;
const CONTENT: f32 = 60.0;
/// Below these a pet is too worn out to run.
const RUN_MIN_ENERGY: f32 = 5.0;
const RUN_MIN_HEALTH: f32 = 20.0;

/// What a pet looks like. New pets take the looks in [`PetLook::SEQUENCE`]
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PetLook {
    /// Shoulder-length brown hair, yellow jumper.
    #[default]
    Girl,
    /// Black bob with bangs over the eyes.
    Bob,
    /// Unkempt brown hair, a glare and a grin.
    Scruffy,
    /// A cheerful golden retriever.
    Retriever,
}

impl PetLook {
    pub const SEQUENCE: [PetLook; 4] = [PetLook::Girl, PetLook::Bob, PetLook::Scruffy, PetLook::Retriever];

    /// The look of the `n`th pet (0-based), repeating the sequence.
    pub fn nth(n: usize) -> Self {
        Self::SEQUENCE[n % Self::SEQUENCE.len()]
    }

    /// Its place in [`PetLook::SEQUENCE`] (and so the starting pet's name).
    pub fn index(self) -> usize {
        Self::SEQUENCE.iter().position(|l| *l == self).unwrap_or(0)
    }

    /// How wide its shadow is.
    pub fn shadow_width(self) -> u32 {
        match self {
            PetLook::Retriever => 28,
            PetLook::Scruffy => 17,
            PetLook::Girl | PetLook::Bob => 15,
        }
    }

    /// Sprite frames: `obj/<prefix>_{idle1,idle2,walk1,walk2}.png`.
    pub fn sprite_prefix(self) -> &'static str {
        match self {
            PetLook::Girl => "girl",
            PetLook::Bob => "bob",
            PetLook::Scruffy => "scruffy",
            PetLook::Retriever => "retriever",
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualPet {
    pub name: String,
    pub age: f32,
    pub health: f32,
    #[serde(default = "full")]
    pub energy: f32,
    pub happiness: f32,
    #[serde(default)]
    pub look: PetLook,
    #[serde(default = "first_level")]
    pub level: u32,
    /// XP toward the next level.
    #[serde(default)]
    pub xp: u32,
    /// What it's wearing.
    #[serde(default)]
    pub gear: Equipment,
    /// Gold it has picked up and is keeping (see [`crate::habits`]).
    #[serde(default)]
    pub hoard: f32,
    /// The hat it's attached to, if it's the sort to be (see [`crate::moods`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beloved_hat: Option<crate::gear::Gear>,
    /// Remains it has already seen (their ids), so each upsets it once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<u32>,
}

fn full() -> f32 {
    STAT_MAX
}

fn first_level() -> u32 {
    1
}

/// XP needed to go from `level` to the next.
pub fn xp_to_next(level: u32) -> u32 {
    (10.0 * (level as f32).powf(1.6)).round() as u32
}

impl VirtualPet {
    pub fn new(name: impl Into<String>, look: PetLook) -> Self {
        VirtualPet {
            name: name.into(),
            age: 0.0,
            health: STAT_MAX,
            energy: 80.0,
            happiness: 70.0,
            look,
            level: 1,
            xp: 0,
            gear: Equipment::default(),
            hoard: 0.0,
            beloved_hat: None,
            seen: Vec::new(),
        }
    }

    pub fn max_health(&self) -> f32 {
        STAT_MAX + HEALTH_PER_LEVEL * self.level.saturating_sub(1) as f32
    }

    pub fn max_energy(&self) -> f32 {
        STAT_MAX + ENERGY_PER_LEVEL * self.level.saturating_sub(1) as f32
    }

    /// Damage per hit in a fight.
    pub fn damage(&self) -> f32 {
        BASE_DAMAGE * DAMAGE_GROWTH.powi(self.level.saturating_sub(1) as i32)
    }

    /// What a hit does: [`Self::damage`], or half that with no energy left.
    pub fn attack(&self) -> f32 {
        if self.energy > 0.0 { self.damage() } else { self.damage() * 0.5 }
    }

    /// Adds `xp`, levelling up as often as it covers. A level-up also adds
    /// the health and energy it raises the maximums by. Returns the levels
    /// gained.
    pub fn gain_xp(&mut self, xp: u32) -> u32 {
        self.xp += xp;
        let mut gained = 0;
        while self.xp >= xp_to_next(self.level) {
            self.xp -= xp_to_next(self.level);
            self.level += 1;
            gained += 1;
            self.health = (self.health + HEALTH_PER_LEVEL).min(self.max_health());
            self.energy = (self.energy + ENERGY_PER_LEVEL).min(self.max_energy());
        }
        gained
    }

    /// Whether it has the energy and health to run on a treadmill (and, for
    /// Tama, the heart for it).
    pub fn can_run(&self) -> bool {
        self.energy > RUN_MIN_ENERGY
            && self.health > RUN_MIN_HEALTH
            && (self.look != PetLook::Bob || self.happiness >= TAMA_RUN_MOOD)
    }

    /// Food units it could eat before it's full.
    pub fn appetite(&self) -> f32 {
        (self.max_energy() - self.energy).max(0.0) / ENERGY_PER_FOOD
    }

    /// Eats `units` of food.
    pub fn eat(&mut self, units: f32) {
        self.energy = (self.energy + units * ENERGY_PER_FOOD).min(self.max_energy());
        self.happiness = (self.happiness + units * HAPPY_PER_FOOD).min(STAT_MAX);
    }

    /// Advances the stats by `dt` seconds, `running` or not.
    pub fn tick(&mut self, dt: f32, running: bool) {
        self.age += dt;
        let drain = ENERGY_DRAIN + if running { RUN_DRAIN } else { 0.0 };
        self.energy = (self.energy - drain * dt).max(0.0);

        if self.energy <= 0.0 {
            self.health -= STARVING * dt;
        } else if self.energy > WELL_FED {
            self.health += HEALING * dt;
        }
        self.health = self.health.clamp(0.0, self.max_health());

        let mut mood = -HAPPY_FADE;
        if running {
            mood += if self.look == PetLook::Retriever { HAPPY_RUN_DOG } else { -HAPPY_RUN };
        }
        if self.energy < TIRED {
            mood -= HAPPY_TIRED;
        }
        if !running && self.energy > CONTENT && self.health > CONTENT {
            mood += HAPPY_REST;
        }
        self.happiness = (self.happiness + mood * dt).clamp(0.0, STAT_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pet_out_of_energy_hits_half_as_hard() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        assert_eq!(pet.attack(), pet.damage());
        pet.energy = 0.0;
        assert_eq!(pet.attack(), pet.damage() * 0.5);
    }

    #[test]
    fn running_tires_a_pet_faster_than_resting() {
        let mut resting = VirtualPet::new("A", PetLook::Girl);
        let mut running = resting.clone();
        resting.tick(10.0, false);
        running.tick(10.0, true);
        assert!(resting.energy < 80.0, "time didn't drain energy");
        assert!(running.energy < resting.energy, "running didn't drain more");
        assert!(running.happiness < resting.happiness);
    }

    #[test]
    fn food_restores_energy_up_to_full() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        pet.energy = 20.0;
        assert_eq!(pet.appetite(), 80.0 / ENERGY_PER_FOOD);
        let before = pet.happiness;
        pet.eat(2.0);
        assert_eq!(pet.energy, 45.0);
        assert!(pet.happiness > before);
        pet.eat(100.0);
        assert_eq!(pet.energy, STAT_MAX);
        assert_eq!(pet.appetite(), 0.0);
    }

    #[test]
    fn starving_costs_health_and_rest_restores_it() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        pet.energy = 0.0;
        pet.tick(40.0, false);
        assert_eq!(pet.health, STAT_MAX - STARVING * 40.0);
        assert!(!pet.can_run() || pet.energy > 0.0);
        pet.eat(8.0);
        let starved = pet.health;
        pet.tick(10.0, false);
        assert!(pet.health > starved, "health didn't recover once fed");
    }

    #[test]
    fn biscuit_enjoys_running_and_glum_tama_wont() {
        let mut biscuit = VirtualPet::new("Biscuit", PetLook::Retriever);
        let before = biscuit.happiness;
        biscuit.tick(10.0, true);
        assert!(biscuit.happiness > before, "running didn't cheer Biscuit up");

        let mut tama = VirtualPet::new("Tama", PetLook::Bob);
        tama.happiness = TAMA_RUN_MOOD;
        assert!(tama.can_run());
        tama.happiness = TAMA_RUN_MOOD - 1.0;
        assert!(!tama.can_run());
        let mut pochi = VirtualPet::new("Pochi", PetLook::Girl);
        pochi.happiness = 0.0;
        assert!(pochi.can_run(), "only Tama minds");
    }

    #[test]
    fn worn_out_pets_cant_run() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        assert!(pet.can_run());
        pet.energy = 2.0;
        assert!(!pet.can_run());
        pet.energy = 80.0;
        pet.health = 10.0;
        assert!(!pet.can_run());
    }

    #[test]
    fn looks_follow_the_sequence() {
        assert_eq!(PetLook::nth(0), PetLook::Girl);
        assert_eq!(PetLook::nth(1), PetLook::Bob);
        assert_eq!(PetLook::nth(2), PetLook::Scruffy);
        assert_eq!(PetLook::nth(3), PetLook::Retriever);
        assert_eq!(PetLook::nth(4), PetLook::Girl);
    }

    #[test]
    fn old_saves_load_with_full_energy_and_the_first_look() {
        // Saves from before energy had hunger and sleep instead.
        let old = "(name:\"Pochi\",age:1.0,max_age:3600.0,health:5.0,happiness:5.0,hunger:9.0,sleep:5.0)";
        let pet: VirtualPet = ron::from_str(old).unwrap();
        assert_eq!(pet.energy, STAT_MAX);
        assert_eq!(pet.look, PetLook::Girl);
        assert_eq!((pet.level, pet.xp), (1, 0));
    }

    #[test]
    fn levels_raise_damage_and_the_maximums() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        assert_eq!((pet.level, pet.max_health(), pet.max_energy()), (1, STAT_MAX, STAT_MAX));
        let hit = pet.damage();
        assert_eq!(pet.gain_xp(xp_to_next(1) - 1), 0);
        assert_eq!(pet.gain_xp(1), 1);
        assert_eq!(pet.level, 2);
        assert_eq!(pet.xp, 0);
        assert!(pet.damage() > hit);
        assert!(pet.max_health() > STAT_MAX && pet.max_energy() > STAT_MAX);
        assert_eq!(pet.health, pet.max_health(), "a full pet stays full");
        // A big haul covers several levels, and the leftover carries over.
        let gained = pet.gain_xp(xp_to_next(2) + xp_to_next(3) + 3);
        assert_eq!((gained, pet.level, pet.xp), (2, 4, 3));
        // More levels cost more.
        assert!(xp_to_next(10) > xp_to_next(9));
    }

    #[test]
    fn levelled_pets_eat_and_heal_to_their_higher_maximums() {
        let mut pet = VirtualPet::new("A", PetLook::Girl);
        pet.level = 5;
        pet.energy = 0.0;
        pet.eat(100.0);
        assert_eq!(pet.energy, pet.max_energy());
        pet.health = STAT_MAX;
        pet.tick(60.0, false);
        assert!(pet.health > STAT_MAX);
    }
}
