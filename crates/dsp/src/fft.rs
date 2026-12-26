use std::f32::consts::TAU;

pub struct Fft {
    turns: Vec<(f32, f32)>,
    order: Vec<u32>,
}

impl Fft {
    pub fn new(size: usize) -> Self {
        let size = size.next_power_of_two().max(2);
        let bits = size.trailing_zeros();
        let turn = |i: usize| (TAU * i as f32 / size as f32).sin_cos();
        Self {
            turns: (0..size / 2).map(turn).map(|(sin, cos)| (cos, -sin)).collect(),
            order: (0..size as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
        }
    }

    pub fn size(&self) -> usize {
        self.order.len()
    }

    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let size = self.size();
        let (re, im) = (&mut re[..size], &mut im[..size]);
        for (i, &to) in self.order.iter().enumerate() {
            let to = to as usize;
            if i < to {
                re.swap(i, to);
                im.swap(i, to);
            }
        }
        let mut half = 1;
        while half < size {
            let stride = size / (half * 2);
            for (re, im) in re.chunks_exact_mut(half * 2).zip(im.chunks_exact_mut(half * 2)) {
                let (ra, rb) = re.split_at_mut(half);
                let (ia, ib) = im.split_at_mut(half);
                for k in 0..half {
                    let (c, s) = self.turns[k * stride];
                    let x = rb[k] * c - ib[k] * s;
                    let y = rb[k] * s + ib[k] * c;
                    (rb[k], ib[k]) = (ra[k] - x, ia[k] - y);
                    (ra[k], ia[k]) = (ra[k] + x, ia[k] + y);
                }
            }
            half *= 2;
        }
    }

    pub fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        self.forward(im, re);
        let scale = 1.0 / self.size() as f32;
        re[..self.size()].iter_mut().chain(im[..self.size()].iter_mut()).for_each(|x| *x *= scale);
    }
}

pub fn hann(size: usize) -> Vec<f32> {
    (0..size).map(|i| 0.5 - 0.5 * (TAU * i as f32 / size as f32).cos()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transform_finds_a_tone_and_goes_back() {
        let fft = Fft::new(256);
        let tone: Vec<f32> = (0..256).map(|i| (TAU * 9.0 * i as f32 / 256.0).cos() + 0.25).collect();
        let (mut re, mut im) = (tone.clone(), vec![0.0; 256]);
        fft.forward(&mut re, &mut im);
        assert!((re[9] - 128.0).abs() < 1e-2 && (re[0] - 64.0).abs() < 1e-2 && re[10].abs() < 1e-2);
        fft.inverse(&mut re, &mut im);
        assert!(re.iter().zip(&tone).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(im.iter().all(|x| x.abs() < 1e-4));
    }
}
