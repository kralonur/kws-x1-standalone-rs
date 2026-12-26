//! The ripple spectrum's transform: a real FFT of one capture, in place. One
//! loop for all stages; `microfft`, the reference in the tests, compiles one
//! copy of its loop per stage (2.4 KB) and gives the same bits.

use crate::ripple::SAMPLE_COUNT as N;

/// Complex points: even samples are the real parts, odd ones the imaginary.
const POINTS: usize = N / 2;
const QUARTER: usize = N / 4;
const _: () = assert!(N.is_power_of_two());

/// `sin(2 pi n / N)` over the first quarter turn, both ends included.
static SINE: [f32; QUARTER + 1] = {
    let mut table = [0.0; QUARTER + 1];
    let mut n = 0;
    while n <= QUARTER {
        table[n] = sin(core::f64::consts::TAU * n as f64 / N as f64) as f32;
        n += 1;
    }
    table
};

/// Taylor series, at compile time: exact to f64 within the first quarter turn.
const fn sin(angle: f64) -> f64 {
    let (mut term, mut sum, mut n) = (angle, angle, 1.0);
    while n < 13.0 {
        term *= -angle * angle / (2.0 * n * (2.0 * n + 1.0));
        sum += term;
        n += 1.0;
    }
    sum
}

/// `exp(-2 pi i n / N)`, for up to half a turn.
fn twiddle(n: usize) -> (f32, f32) {
    match n.checked_sub(QUARTER) {
        None => (SINE[QUARTER - n], -SINE[n]),
        Some(n) => (-SINE[n], -SINE[QUARTER - n]),
    }
}

/// Apply one twiddle to the same butterfly in every block of this stage.
/// Stop at `POINTS - half` so both `a` and `a + half` are in bounds.
fn butterflies(
    values: &mut [f32; N],
    half: usize,
    mut a: usize,
    rotate: impl Fn(f32, f32) -> (f32, f32),
) {
    while a < POINTS - half {
        let b = a + half;
        let (y_re, y_im) = rotate(values[2 * b], values[2 * b + 1]);
        let (a_re, a_im) = (values[2 * a], values[2 * a + 1]);
        (values[2 * a], values[2 * a + 1]) = (a_re + y_re, a_im + y_im);
        (values[2 * b], values[2 * b + 1]) = (a_re - y_re, a_im - y_im);
        a += 2 * half;
    }
}

/// Transform `values` into the bins 0 to N/2 - 1, each its real part followed
/// by its imaginary part. Bin 0 is DC and, as its imaginary part, Nyquist.
pub fn real(values: &mut [f32; N]) {
    for from in 0..POINTS {
        let to = from.reverse_bits() >> (usize::BITS - POINTS.ilog2());
        if to > from {
            values.swap(2 * from, 2 * to);
            values.swap(2 * from + 1, 2 * to + 1);
        }
    }
    let mut half = 1;
    while half < POINTS {
        // Choose the identity and -i rotations outside the butterfly loop.
        butterflies(values, half, 0, |x, y| (x, y));
        for k in 1..half {
            if 2 * k == half {
                butterflies(values, half, k, |x, y| (y, -x));
            } else {
                let (re, im) = twiddle(k * (POINTS / half));
                butterflies(values, half, k, |x, y| (re * x - im * y, re * y + im * x));
            }
        }
        half *= 2;
    }
    // Separate the spectra of the even and the odd samples.
    let (re, im) = (values[0], values[1]);
    (values[0], values[1]) = (re + im, re - im);
    for k in 1..POINTS / 2 {
        let (re, im) = twiddle(k);
        let n = POINTS - k;
        let (k_re, k_im) = (values[2 * k], values[2 * k + 1]);
        let (n_re, n_im) = (values[2 * n], values[2 * n + 1]);
        let (sum_re, sum_im) = ((k_re + n_re) / 2.0, (k_im + n_im) / 2.0);
        let (diff_re, diff_im) = ((k_re - n_re) / 2.0, (k_im - n_im) / 2.0);
        values[2 * k] = sum_re + re * sum_im + im * diff_re;
        values[2 * k + 1] = diff_im + im * sum_im - re * diff_re;
        values[2 * n] = sum_re - re * sum_im - im * diff_re;
        values[2 * n + 1] = -diff_im + im * sum_im - re * diff_re;
    }
    values[POINTS + 1] = -values[POINTS + 1];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift32: repeatable noise.
    fn noise(state: &mut u32) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        (*state >> 20) as f32 - 2048.0
    }

    #[test]
    fn same_bits_as_microfft() {
        let mut state = 1;
        for round in 0..200 {
            let mut values: [f32; N] = core::array::from_fn(|n| match round {
                0 => 0.0,
                1 => 1.0,
                2 => f32::from(n == 1),
                3 => f32::from(n == N - 1),
                _ => noise(&mut state) / round as f32,
            });
            let mut expected = values;
            let expected = microfft::real::rfft_1024(&mut expected);
            real(&mut values);
            for (bin, (value, expected)) in values.chunks_exact(2).zip(expected).enumerate() {
                // Equal but for the sign of a zero.
                assert_eq!(value, [expected.re, expected.im], "round {round} bin {bin}");
            }
        }
    }
}
