//! The console plug-in's random numbers: a counter put through an integer hash.

#[derive(Clone, Debug, Default)]
pub struct Noise {
    counter: u32,
}

impl Noise {
    /// Uniform in `-1.0..=1.0`.
    pub fn signed(&mut self) -> f32 {
        self.counter = self.counter.wrapping_add(1);
        let n = (self.counter << 13) ^ self.counter;
        let n = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(15731).wrapping_add(789_221)).wrapping_add(1_376_312_589);
        1.0 - (n & 0x7fff_ffff) as f32 / 1_073_741_824.0
    }

    /// Uniform in `0.0..=1.0`.
    pub fn unit(&mut self) -> f32 {
        (self.signed() + 1.0) * 0.5
    }
}
