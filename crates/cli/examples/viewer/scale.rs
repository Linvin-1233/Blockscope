pub struct Scale {
    pub enabled: bool,
    ratio: f64,
    budget: f64,
    samples: [f64; 5],
    count: usize,
    sampled_ratio: f64,
}

impl Scale {
    pub fn new(enabled: bool, fps: u32) -> Self {
        Self {
            enabled,
            ratio: 1.,
            budget: 1. / f64::from(fps),
            samples: [0.; 5],
            count: 0,
            sampled_ratio: 1.,
        }
    }

    pub fn ratio(&self, moving: bool) -> f64 {
        if moving && self.enabled {
            self.ratio
        } else {
            1.
        }
    }

    pub fn reset(&mut self) {
        self.ratio = 1.;
        self.count = 0;
    }

    pub fn observe(&mut self, seconds: f64, moving: bool) {
        let ratio = self.ratio(moving);
        if ratio != self.sampled_ratio {
            self.sampled_ratio = ratio;
            self.count = 0;
        }
        self.samples[self.count] = seconds;
        self.count += 1;
        if self.count < self.samples.len() {
            return;
        }
        self.count = 0;
        // Ignore isolated stalls. Ray cost tracks pixel count; leave headroom
        // for changes in view and recover gradually with a separate threshold.
        self.samples.sort_unstable_by(f64::total_cmp);
        let load = self.samples[2] / self.budget;
        if load > 1. {
            self.ratio = (ratio * (0.70 / load).sqrt()).max(0.125);
        } else if !moving || load < 0.52 {
            self.ratio = (ratio * 1.1).min(1.);
        }
    }
}

#[test]
fn only_sustained_overload_reduces_motion_resolution() {
    let mut scale = Scale::new(true, 90);
    for _ in 0..20 {
        scale.observe(0.010, true);
    }
    scale.observe(0.050, true);
    assert_eq!(scale.ratio(true), 1.);
    for _ in 0..4 {
        scale.observe(0.030, true);
    }
    let reduced = scale.ratio(true);
    assert!(reduced < 1.);
    for _ in 0..24 {
        scale.observe(0.010, true);
    }
    assert_eq!(scale.ratio(true), reduced);
    assert_eq!(scale.ratio(false), 1.);
    scale.enabled = false;
    assert_eq!(scale.ratio(true), 1.);
}
