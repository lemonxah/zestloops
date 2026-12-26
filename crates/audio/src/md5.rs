const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];

pub struct Md5 {
    state: [u32; 4],
    sines: [u32; 64],
    held: Vec<u8>,
    length: u64,
}

impl Default for Md5 {
    fn default() -> Self {
        let sine = |i: usize| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32;
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            sines: std::array::from_fn(sine),
            held: Vec::new(),
            length: 0,
        }
    }
}

impl Md5 {
    pub fn add(&mut self, data: &[u8]) {
        self.length += data.len() as u64;
        self.held.extend_from_slice(data);
        let whole = self.held.len() / 64 * 64;
        let held = std::mem::take(&mut self.held);
        held[..whole].as_chunks::<64>().0.iter().for_each(|block| self.block(block));
        self.held.extend_from_slice(&held[whole..]);
    }

    fn block(&mut self, block: &[u8; 64]) {
        let word = |i: usize| u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (mix, at) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a.wrapping_add(mix).wrapping_add(self.sines[i]).wrapping_add(word(at));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
        }
        for (state, new) in self.state.iter_mut().zip([a, b, c, d]) {
            *state = state.wrapping_add(new);
        }
    }

    pub fn finish(mut self) -> [u8; 16] {
        let bits = self.length * 8;
        let mut end = vec![0x80];
        let zeros = (119 - self.held.len() % 64) % 64;
        end.resize(1 + zeros, 0);
        end.extend(bits.to_le_bytes());
        self.add(&end);
        let mut sum = [0; 16];
        sum.as_chunks_mut::<4>().0.iter_mut().zip(self.state).for_each(|(to, word)| to.copy_from_slice(&word.to_le_bytes()));
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(data: &[u8]) -> String {
        let mut md5 = Md5::default();
        data.chunks(7).for_each(|part| md5.add(part));
        md5.finish().iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn known_sums() {
        assert_eq!(text(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(text(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        let long = b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(text(long), "57edf4a22be3c955ac49da2e2107b67a");
    }
}
