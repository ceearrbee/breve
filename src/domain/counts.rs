use crate::support::i18n::ngettext;

pub(crate) fn rooms(count: impl TryInto<u32> + std::fmt::Display + Copy) -> String {
    ngettext("{n} room", "{n} rooms", count)
}

pub(crate) fn people(count: impl TryInto<u32> + std::fmt::Display + Copy) -> String {
    ngettext("{n} person", "{n} people", count)
}

pub(crate) fn members(count: impl TryInto<u32> + std::fmt::Display + Copy) -> String {
    ngettext("{n} member", "{n} members", count)
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_count_names_its_noun() {
        assert_eq!(super::rooms(1_usize), "1 room");
        assert_eq!(super::people(3_u64), "3 people");
        assert_eq!(super::members(2_u32), "2 members");
        assert_eq!(super::members(1_u64), "1 member");
        assert_eq!(super::members(0_u64), "0 members");
    }
}
