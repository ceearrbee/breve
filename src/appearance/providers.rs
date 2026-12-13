//! Dynamic CSS providers for each appearance setting, stacked by priority over the stylesheet.

use std::cell::RefCell;

/// Layers over the static stylesheet. A later layer wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layer {
    SkinStyles,
    Skin,
    Accent,
    Density,
    Font,
    /// Interface size: the spacing scale and the inherited icon size.
    Scale,
    RoomZoom,
    Dark,
    /// A plain `.message-list` rule in the skin or the dark sheet beats a tint at a lower priority,
    /// whatever its specificity.
    Tint,
    RoomBackground,
    /// High contrast removes the decorative tints, and libadwaita swaps the base colors.
    HighContrast,
    /// GTK sorts providers by priority before specificity. The motion sheet's blanket `*` rule
    /// therefore beats every layer below it, including scoped skins on the tint layer.
    Motion,
}

impl Layer {
    pub(super) const ALL: [Self; 12] = [
        Self::SkinStyles,
        Self::Skin,
        Self::Accent,
        Self::Density,
        Self::Font,
        Self::Scale,
        Self::RoomZoom,
        Self::Dark,
        Self::Tint,
        Self::RoomBackground,
        Self::HighContrast,
        Self::Motion,
    ];

    /// Skin styles sit just under the base sheet. A base rule that carries meaning (kept whole
    /// there) therefore wins over them, as it did in one sheet. Every other layer is above the base.
    pub(super) const fn priority(self) -> u32 {
        match self {
            Self::SkinStyles => gtk::STYLE_PROVIDER_PRIORITY_APPLICATION - 1,
            _ => gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + self as u32,
        }
    }
}

// One provider and the CSS it last loaded. `None` until the provider is added to the display.
struct Slot {
    provider: gtk::CssProvider,
    loaded: RefCell<Option<String>>,
}

impl Slot {
    fn new() -> Self {
        Self {
            provider: gtk::CssProvider::new(),
            loaded: RefCell::new(None),
        }
    }
}

thread_local! {
    static SLOTS: [Slot; Layer::ALL.len()] = std::array::from_fn(|_| Slot::new());
}

pub(super) fn install(layer: Layer, css: &str) {
    SLOTS.with(|slots| load(&slots[layer as usize], layer.priority(), css));
}

// A load restyles every window, so unchanged CSS isn't loaded again.
fn load(slot: &Slot, priority: u32, css: &str) {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    // The borrow ends before the load: a restyle runs handlers, and one can install a sheet again.
    let first = match slot.loaded.replace(Some(css.to_owned())) {
        Some(held) if held == css => return,
        held => held.is_none(),
    };
    slot.provider.load_from_string(css);
    if first {
        gtk::style_context_add_provider_for_display(&display, &slot.provider, priority);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_rises_layer_by_layer() {
        assert!(Layer::SkinStyles.priority() < gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        assert!(Layer::SkinStyles.priority() > gtk::STYLE_PROVIDER_PRIORITY_THEME);
        let mut below = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        for (index, layer) in Layer::ALL.into_iter().enumerate().skip(1) {
            assert_eq!(layer as usize, index, "{layer:?} out of order");
            assert!(layer.priority() > below, "{layer:?}");
            below = layer.priority();
        }
        assert_eq!(Layer::ALL.last(), Some(&Layer::Motion));
        assert!(Layer::Motion.priority() < gtk::STYLE_PROVIDER_PRIORITY_USER);
    }

    #[test]
    fn motion_layer_tops_every_layer() {
        for layer in Layer::ALL {
            assert!(layer.priority() <= Layer::Motion.priority(), "{layer:?}");
        }
    }

    #[test]
    fn same_sheet_loads_once() {
        skip_without_gtk!();
        let probe = Slot::new();
        let loads = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = loads.clone();
        // Each load parses the CSS, and an unknown property reports an error.
        probe
            .provider
            .connect_parsing_error(move |_, _, _| counted.set(counted.get() + 1));
        let priority = Layer::Skin.priority();
        let sheet = ".probe { not-a-property: 1; }";
        load(&probe, priority, sheet);
        load(&probe, priority, sheet);
        assert_eq!(loads.get(), 1, "second load skipped");
        load(&probe, priority, ".probe { also-not: 2; }");
        assert_eq!(loads.get(), 2, "a new sheet loads");
    }
}
