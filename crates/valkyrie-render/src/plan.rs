//! Where in one block of memory each texture goes, given when it is needed. Two that are never
//! needed at the same time may lie in the same place.

/// A block of memory wanted from pass `first` to pass `last`, both included.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Want {
    pub bytes: u64,
    pub align: u64,
    pub first: usize,
    pub last: usize,
}

/// A place for each, and the bytes of the block that holds them all. The largest are placed
/// first, each at the lowest place free for as long as it lives.
pub(crate) fn place(wants: &[Want]) -> (Vec<u64>, u64) {
    let mut order: Vec<usize> = (0..wants.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(wants[i].bytes), i));
    let mut places = vec![0; wants.len()];
    let mut placed: Vec<usize> = Vec::new();
    let mut total = 0;
    for i in order {
        let want = wants[i];
        let mut taken: Vec<(u64, u64)> = placed
            .iter()
            .filter(|&&j| wants[j].first <= want.last && want.first <= wants[j].last)
            .map(|&j| (places[j], places[j] + wants[j].bytes))
            .collect();
        taken.sort_unstable();
        let mut at = 0;
        for (start, end) in taken {
            if at + want.bytes <= start {
                break;
            }
            at = at.max(end.next_multiple_of(want.align));
        }
        places[i] = at;
        total = total.max(at + want.bytes);
        placed.push(i);
    }
    (places, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(bytes: u64, first: usize, last: usize) -> Want {
        Want { bytes, align: 64, first, last }
    }

    #[test]
    fn what_never_lives_together_shares_a_place() {
        let (places, total) = place(&[want(128, 0, 1), want(128, 2, 3), want(64, 1, 2)]);
        assert_eq!(places, [0, 0, 128]);
        assert_eq!(total, 192);
    }

    #[test]
    fn nothing_alive_together_overlaps_and_places_are_aligned() {
        // Sizes and lives that follow no pattern.
        let wants: Vec<Want> = (0..60u64)
            .map(|i| want(64 * (1 + i * 7 % 13), (i * 5 % 17) as usize, (i * 5 % 17 + i % 4) as usize))
            .collect();
        let (places, total) = place(&wants);
        for (i, a) in wants.iter().enumerate() {
            assert_eq!(places[i] % a.align, 0);
            assert!(places[i] + a.bytes <= total);
            for (j, b) in wants.iter().enumerate().skip(i + 1) {
                let together = a.first <= b.last && b.first <= a.last;
                let apart = places[i] + a.bytes <= places[j] || places[j] + b.bytes <= places[i];
                assert!(!together || apart, "{i} and {j} overlap");
            }
        }
        assert_eq!(place(&wants), (places, total), "the same wants, the same places");
    }

    #[test]
    fn a_gap_is_used() {
        // The third fits between the two that live when it does.
        let (places, _) = place(&[want(128, 0, 5), want(128, 0, 0), want(64, 1, 5)]);
        assert_eq!(places, [0, 128, 128]);
    }
}
