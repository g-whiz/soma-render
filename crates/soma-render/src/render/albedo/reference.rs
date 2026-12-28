const SMALLEST_WIDTH: f64 = 1.0e-3;

#[derive(Clone, Copy)]
pub(in crate::render) struct Lobe {
    width: f64,
    index: f64,
}

impl Lobe {
    pub(in crate::render) fn new(roughness: f64, index: f64) -> Self {
        Self {
            width: roughness.powi(2).max(SMALLEST_WIDTH),
            index,
        }
    }

    pub(in crate::render) fn fresnel(self, cosine: f64) -> f64 {
        if self.index.is_infinite() {
            return 1.0;
        }
        let g_squared = self.index * self.index - 1.0 + cosine * cosine;
        if g_squared <= 0.0 {
            return 1.0;
        }
        let g = g_squared.sqrt();
        let ratio = (g - cosine) / (g + cosine);
        let other = (cosine * (g + cosine) - 1.0) / (cosine * (g - cosine) + 1.0);
        0.5 * ratio * ratio * (1.0 + other * other)
    }

    fn masking(self, cosine: f64) -> f64 {
        let tangent = cosine.acos().tan() * self.width;
        0.5 * (tangent.hypot(1.0) - 1.0)
    }

    pub(in crate::render) fn joint_masking(self, cosine_out: f64, cosine_in: f64) -> f64 {
        1.0 / (1.0 + self.masking(cosine_out) + self.masking(cosine_in))
    }

    pub(in crate::render) fn albedo(self, cosine: f64, radial: u16, azimuthal: u16) -> f64 {
        let sine = cosine.acos().sin();
        let mut sum = 0.0;
        for step in 0..azimuthal {
            let turn = (f64::from(step) + 0.5) / f64::from(azimuthal);
            let along = (std::f64::consts::PI * turn).cos();
            for step in 0..radial {
                let share = (f64::from(step) + 0.5) / f64::from(radial);
                let steep = share.powi(4);
                let slope = self.width * ((1.0 - steep) / steep).sqrt();
                let upright = slope.hypot(1.0).recip();
                let facing = upright * (cosine + sine * slope * along);
                let cosine_in = 2.0 * facing * upright - cosine;
                if facing > 0.0 && cosine_in > 0.0 {
                    sum += 4.0
                        * share.powi(3)
                        * self.fresnel(facing)
                        * self.joint_masking(cosine, cosine_in)
                        * facing
                        / (cosine * upright);
                }
            }
        }
        sum / (f64::from(radial) * f64::from(azimuthal))
    }

    pub(in crate::render) fn single_masking(self, cosine: f64) -> f64 {
        1.0 / (1.0 + self.masking(cosine))
    }

    pub(in crate::render) fn interface_albedo(
        self,
        cosine: f64,
        radial: u16,
        azimuthal: u16,
    ) -> f64 {
        let sine = cosine.acos().sin();
        let mut sum = 0.0;
        for step in 0..azimuthal {
            let turn = (f64::from(step) + 0.5) / f64::from(azimuthal);
            let along = (std::f64::consts::PI * turn).cos();
            for step in 0..radial {
                let share = (f64::from(step) + 0.5) / f64::from(radial);
                let steep = share.powi(4);
                let slope = self.width * ((1.0 - steep) / steep).sqrt();
                let upright = slope.hypot(1.0).recip();
                let facing = upright * (cosine + sine * slope * along);
                if facing <= 0.0 {
                    continue;
                }
                let reflected = self.fresnel(facing.min(1.0));
                let above = 2.0 * facing * upright - cosine;
                let mut kept = 0.0;
                if above > 0.0 {
                    kept += reflected * self.joint_masking(cosine, above);
                }
                let sine_inside = facing.min(1.0).acos().sin() / self.index;
                if reflected < 1.0 && sine_inside < 1.0 {
                    let inside = sine_inside.asin().cos();
                    let below = inside * upright - (facing * upright - cosine) / self.index;
                    if below > 0.0 {
                        kept += (1.0 - reflected)
                            * self.single_masking(cosine)
                            * self.single_masking(below.min(1.0));
                    }
                }
                sum += 4.0 * share.powi(3) * kept * facing / (cosine * upright);
            }
        }
        sum / (f64::from(radial) * f64::from(azimuthal))
    }

    pub(in crate::render) fn density_of_normals(self, cosine: f64) -> f64 {
        let squared = self.width * self.width;
        let spread = cosine * cosine * (squared - 1.0) + 1.0;
        squared / (std::f64::consts::PI * spread * spread)
    }

    pub(in crate::render) fn width(self) -> f64 {
        self.width
    }
}
