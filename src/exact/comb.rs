//! Combinatorial helpers: binomials, colex ranking of bit sets, Gosper's hack.
//!
//! A k-subset of `{0..n}` is a bit mask. Its colex rank is
//! `sum_i C(e_i, i)` over its elements `e_1 < e_2 < ... < e_k` (i from 1).
//! Iterating masks with Gosper's hack visits k-subsets in increasing numeric
//! order, which is exactly colex order, so the loop counter is the rank.

const N: usize = 26;

const fn build_binomials() -> [[u64; N]; N] {
    let mut t = [[0u64; N]; N];
    let mut n = 0;
    while n < N {
        t[n][0] = 1;
        let mut k = 1;
        while k <= n {
            t[n][k] = t[n - 1][k - 1] + if k < n { t[n - 1][k] } else { 0 };
            k += 1;
        }
        n += 1;
    }
    t
}

static BINOMIALS: [[u64; N]; N] = build_binomials();

#[inline(always)]
pub fn binom(n: u32, k: u32) -> u64 {
    if k > n { 0 } else { BINOMIALS[n as usize][k as usize] }
}

#[inline(always)]
pub fn colex_rank(mask: u32) -> u64 {
    let mut rank = 0;
    let mut i = 1;
    let mut m = mask;
    while m != 0 {
        rank += BINOMIALS[m.trailing_zeros() as usize][i];
        i += 1;
        m &= m - 1;
    }
    rank
}

pub fn colex_unrank(mut rank: u64, k: u32) -> u32 {
    let mut mask = 0;
    for i in (1..=k).rev() {
        let mut e = i - 1;
        while binom(e + 1, i) <= rank {
            e += 1;
        }
        rank -= binom(e, i);
        mask |= 1 << e;
    }
    mask
}

/// Next larger integer with the same number of set bits.
#[inline(always)]
pub fn next_combination(x: u32) -> u32 {
    let c = x.isolate_lowest_one();
    let r = x + c;
    (((r ^ x) >> 2) / c) | r
}

/// Iterates all k-subsets of `{0..n}` in colex order.
pub fn subsets(n: u32, k: u32) -> impl Iterator<Item = u32> {
    let total = binom(n, k);
    let mut x = if k == 0 { 0 } else { (1u32 << k) - 1 };
    (0..total).map(move |_| {
        let cur = x;
        if k > 0 {
            x = next_combination(x);
        }
        cur
    })
}

/// Deletes bit position `p` from `x`, shifting higher bits down by one.
#[inline(always)]
pub fn remove_position(x: u32, p: u32) -> u32 {
    let low = (1u32 << p) - 1;
    (x & low) | ((x >> 1) & !low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binomials() {
        assert_eq!(binom(24, 5), 42504);
        assert_eq!(binom(19, 3), 969);
        assert_eq!(binom(3, 5), 0);
        assert_eq!(binom(0, 0), 1);
    }

    #[test]
    fn rank_matches_iteration_order() {
        for (n, k) in [(6, 3), (10, 4), (12, 5), (9, 0), (7, 7)] {
            for (expected, mask) in subsets(n, k).enumerate() {
                assert_eq!(mask.count_ones(), k);
                assert!(mask < (1 << n));
                assert_eq!(colex_rank(mask), expected as u64);
                assert_eq!(colex_unrank(expected as u64, k), mask);
            }
        }
    }

    #[test]
    fn remove_position_shifts() {
        assert_eq!(remove_position(0b1011, 1), 0b101);
        assert_eq!(remove_position(0b1001, 2), 0b101);
        assert_eq!(remove_position(0b0111, 3), 0b111);
    }
}
