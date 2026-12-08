//! The editor's memory budget, and how close it is to it. The reading
//! itself is the platform's (src/android/memory.rs on a phone); this is the
//! arithmetic, so it is the same everywhere and can be tested anywhere.
//!
//! A phone gives no warning before the kernel or `lmkd` ends a process that
//! has grown too far, and a GPU on a 4 GB phone starts refusing allocations
//! (the wgpu buffer-mapping panics, #28 and #25) well before that. So the
//! editor holds a stated share of the device's memory and says when it is
//! close to it.

/// The editor may hold this fraction of the device's memory.
const BUDGET_SHARE: u64 = 4;
/// ... within these bounds. A 4 GB phone reports about 3.7 GB, so its
/// budget is 925 MB.
const BUDGET_MIN_MB: u64 = 640;
const BUDGET_MAX_MB: u64 = 1400;

/// The budget of a device that reports `total_mb` of memory.
pub fn budget_for(total_mb: u64) -> u64 {
    (total_mb / BUDGET_SHARE).clamp(BUDGET_MIN_MB, BUDGET_MAX_MB)
}

/// How far into its budget the editor is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pressure {
    /// Under 90% of the budget.
    Comfortable,
    /// From 90% of the budget to the budget.
    Tight,
    /// At or past the budget: the point where the GPU starts refusing.
    Over,
}

/// `mb` against `budget`.
pub fn pressure(mb: u64, budget: u64) -> Pressure {
    if mb >= budget {
        Pressure::Over
    } else if mb * 10 >= budget * 9 {
        Pressure::Tight
    } else {
        Pressure::Comfortable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_a_quarter_of_the_device_within_bounds() {
        // A 4 GB phone, 3.7 GB reported.
        assert_eq!(budget_for(3_700), 925);
        // 6 GB and up stop at the ceiling, a small phone at the floor.
        assert_eq!(budget_for(6_000), BUDGET_MAX_MB);
        assert_eq!(budget_for(8_000), BUDGET_MAX_MB);
        assert_eq!(budget_for(2_000), 640);
        assert_eq!(budget_for(0), BUDGET_MIN_MB);
    }

    #[test]
    fn pressure_is_tight_from_ninety_percent_and_over_at_the_budget() {
        let b = 925;
        assert_eq!(pressure(0, b), Pressure::Comfortable);
        assert_eq!(pressure(832, b), Pressure::Comfortable);
        assert_eq!(pressure(833, b), Pressure::Tight);
        assert_eq!(pressure(924, b), Pressure::Tight);
        assert_eq!(pressure(925, b), Pressure::Over);
        assert_eq!(pressure(1_400, b), Pressure::Over);
    }
}
