//! A pet's identity and stats.
//!
//! Every stat runs from 0 to [`STAT_MAX`]:
//! - **Energy** drains over time, faster while running on a treadmill, and is
//!   restored by eating. A pet low on energy goes looking for food (see
//!   [`crate::behavior`]); one with none left can't run.
//! - **Health** falls while a pet has no energy at all and slowly recovers
//!   while it is well fed. A pet in poor health won't run either.
//! - **Happiness** fades slowly, faster while running or tired, grows while a
//!   well-fed, healthy pet rests, and gets a boost from every bite of food.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

pub const STAT_MAX: f32 = 100.0;

/// Energy lost per second just by being awake, and extra per second running.
const ENERGY_DRAIN: f32 = 0.25;
const RUN_DRAIN: f32 = 1.0;
/// Energy and happiness one unit of food gives.
pub const ENERGY_PER_FOOD: f32 = 12.5;
const HAPPY_PER_FOOD: f32 = 3.0;
/// Health lost per second with no energy, and regained per second while the
/// pet has more than [`WELL_FED`] energy.
const STARVING: f32 = 1.0;
const HEALING: f32 = 0.25;
const WELL_FED: f32 = 50.0;
/// Happiness: steady fade, extra while running and while tired, and a gain
/// while resting content.
const HAPPY_FADE: f32 = 0.12;
const HAPPY_RUN: f32 = 0.2;
const HAPPY_TIRED: f32 = 0.4;
const HAPPY_REST: f32 = 0.15;
const TIRED: f32 = 25.0;
const CONTENT: f32 = 60.0;
/// Below these a pet is too worn out to run.
const RUN_MIN_ENERGY: f32 = 5.0;
const RUN_MIN_HEALTH: f32 = 20.0;

/// What a pet looks like. New pets take the looks in [`PetLook::SEQUENCE`]
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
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
}

fn full() -> f32 {
    STAT_MAX
}

impl VirtualPet {
    pub fn new(name: impl Into<String>, look: PetLook) -> Self {
        VirtualPet { name: name.into(), age: 0.0, health: STAT_MAX, energy: 80.0, happiness: 70.0, look }
    }

    /// Whether it has the energy and health to run on a treadmill.
    pub fn can_run(&self) -> bool {
        self.energy > RUN_MIN_ENERGY && self.health > RUN_MIN_HEALTH
    }

    /// Food units it could eat before it's full.
    pub fn appetite(&self) -> f32 {
        (STAT_MAX - self.energy).max(0.0) / ENERGY_PER_FOOD
    }

    /// Eats `units` of food.
    pub fn eat(&mut self, units: f32) {
        self.energy = (self.energy + units * ENERGY_PER_FOOD).min(STAT_MAX);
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
        self.health = self.health.clamp(0.0, STAT_MAX);

        let mut mood = -HAPPY_FADE;
        if running {
            mood -= HAPPY_RUN;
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
        pet.tick(30.0, false);
        assert_eq!(pet.health, 70.0);
        assert!(!pet.can_run() || pet.energy > 0.0);
        pet.eat(8.0);
        pet.tick(10.0, false);
        assert!(pet.health > 70.0, "health didn't recover once fed");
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
    }
}
