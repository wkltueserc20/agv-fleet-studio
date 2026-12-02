/// The map has schematic coordinates, so the unit is a road-network unit.
pub(super) const USE_PER_UNIT: f64 = 0.05;

pub(super) struct Energy {
    remaining: f64,
    traveled: f64,
}

impl Default for Energy {
    fn default() -> Self {
        Self {
            remaining: 85.0,
            traveled: 0.0,
        }
    }
}

impl Energy {
    pub fn percent(&self) -> f64 {
        (self.remaining * 100.0 + 1e-9).floor() / 100.0
    }

    pub fn whole_percent(&self) -> u8 {
        (self.remaining + 1e-9).floor() as u8
    }

    pub fn distance(&self) -> f64 {
        rounded(self.traveled)
    }

    pub fn set_percent(&mut self, percent: u8) {
        self.remaining = f64::from(percent);
    }

    pub fn charge(&mut self, target: u8) -> bool {
        if self.remaining < f64::from(target) {
            self.remaining = (self.remaining + 5.0).min(f64::from(target));
        }
        self.remaining >= f64::from(target)
    }

    pub fn drivable_distance(&self) -> f64 {
        self.remaining / USE_PER_UNIT
    }

    pub fn drive(&mut self, distance: f64) {
        self.traveled += distance;
        self.remaining = (self.remaining - distance * USE_PER_UNIT).max(0.0);
        if self.remaining < 1e-9 {
            self.remaining = 0.0;
        }
    }
}

fn rounded(number: f64) -> f64 {
    (number * 100.0).round() / 100.0
}
