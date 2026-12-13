//! Settings stored as one of a fixed set of strings, and the rows of the control that selects them.

pub(crate) trait StoredChoice: Copy + PartialEq + 'static {
    /// In the order of the control's rows.
    const ALL: &'static [Self];

    fn as_str(self) -> &'static str;

    fn parse(stored: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == stored)
    }

    fn index(self) -> u32 {
        row_of(Self::ALL, &self).unwrap_or(0)
    }

    fn at(index: u32) -> Option<Self> {
        value_at(Self::ALL, index)
    }
}

pub(crate) fn row_of<T: PartialEq>(rows: &[T], value: &T) -> Option<u32> {
    rows.iter()
        .position(|row| row == value)
        .and_then(|index| u32::try_from(index).ok())
}

pub(crate) fn value_at<T: Copy>(rows: &[T], index: u32) -> Option<T> {
    usize::try_from(index)
        .ok()
        .and_then(|index| rows.get(index))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::{row_of, value_at, StoredChoice};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Tide {
        Low,
        High,
    }

    impl StoredChoice for Tide {
        const ALL: &'static [Self] = &[Self::Low, Self::High];

        fn as_str(self) -> &'static str {
            match self {
                Self::Low => "low",
                Self::High => "high",
            }
        }
    }

    #[test]
    fn stored_string_names_its_value() {
        assert_eq!(Tide::parse("low"), Some(Tide::Low));
        assert_eq!(Tide::parse("high"), Some(Tide::High));
        assert_eq!(Tide::parse("High"), None, "the match is exact");
        assert_eq!(Tide::parse(""), None);
    }

    #[test]
    fn value_row_is_all_position() {
        assert_eq!(Tide::Low.index(), 0);
        assert_eq!(Tide::High.index(), 1);
        assert_eq!(Tide::at(0), Some(Tide::Low));
        assert_eq!(Tide::at(1), Some(Tide::High));
        assert_eq!(Tide::at(2), None, "past the last row");
        assert_eq!(Tide::at(u32::MAX), None);
    }

    #[test]
    fn string_table_maps_both_ways() {
        const ROWS: [&str; 3] = ["a", "b", "c"];
        assert_eq!(row_of(&ROWS, &"c"), Some(2));
        assert_eq!(row_of(&ROWS, &"z"), None);
        assert_eq!(value_at(&ROWS, 1), Some("b"));
        assert_eq!(value_at(&ROWS, 3), None);
    }
}
