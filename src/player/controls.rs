//! Control bar of the video player.
//! Clicking the bar doesn't take focus. Only keyboard focus keeps it visible.

use adw::subclass::prelude::*;
use gtk::prelude::*;

mod imp {
    use adw::subclass::prelude::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/player_controls.ui")]
    pub struct PlayerControls {
        #[template_child]
        pub revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub play: TemplateChild<gtk::Button>,
        #[template_child]
        pub time: TemplateChild<gtk::Label>,
        #[template_child]
        pub seek: TemplateChild<gtk::Scale>,
        #[template_child]
        pub sound: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub sound_off: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub level: TemplateChild<gtk::Scale>,
        #[template_child]
        pub enlarge: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlayerControls {
        const NAME: &'static str = "PlayerControls";
        type Type = super::PlayerControls;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PlayerControls {}
    impl WidgetImpl for PlayerControls {}
    impl BinImpl for PlayerControls {}
}

glib::wrapper! {
    pub struct PlayerControls(ObjectSubclass<imp::PlayerControls>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[derive(Debug)]
pub(super) struct Controls {
    pub(super) widget: PlayerControls,
    pub(super) revealer: gtk::Revealer,
    pub(super) bar: gtk::Box,
    pub(super) play: gtk::Button,
    pub(super) time: gtk::Label,
    pub(super) seek: gtk::Scale,
    pub(super) sound: gtk::MenuButton,
    pub(super) sound_off: gtk::ToggleButton,
    pub(super) level: gtk::Scale,
    pub(super) enlarge: gtk::Button,
}

impl Controls {
    pub(super) fn new() -> Self {
        let widget: PlayerControls = glib::Object::new();
        let imp = widget.imp();
        Self {
            revealer: imp.revealer.get(),
            bar: imp.bar.get(),
            play: imp.play.get(),
            time: imp.time.get(),
            seek: imp.seek.get(),
            sound: imp.sound.get(),
            sound_off: imp.sound_off.get(),
            level: imp.level.get(),
            enlarge: imp.enlarge.get(),
            widget,
        }
    }

    pub(super) fn show_playing(&self, playing: bool) {
        let (icon, label) = if playing {
            ("media-playback-pause-symbolic", gettextrs::gettext("Pause"))
        } else {
            ("media-playback-start-symbolic", gettextrs::gettext("Play"))
        };
        set_icon_label(&self.play, icon, &label);
    }

    pub(super) fn show_time(&self, position: i64, duration: i64) {
        let label = super::state::time_label(position, duration);
        // A screen reader reads the time, not the scale's microseconds.
        if self.time.label() != label {
            self.time.set_label(&label);
            self.seek
                .update_property(&[gtk::accessible::Property::ValueText(&label)]);
        }
        #[expect(clippy::cast_precision_loss, reason = "stream length fits f64")]
        let (position, duration) = (position as f64, duration as f64);
        let adjustment = self.seek.adjustment();
        if (adjustment.upper() - duration.max(1.0)).abs() > f64::EPSILON {
            adjustment.set_upper(duration.max(1.0));
        }
        self.seek.set_sensitive(duration > 0.0);
        self.seek.set_value(position);
    }

    pub(super) fn show_sound(&self, volume: f64, muted: bool) {
        self.sound
            .set_icon_name(super::state::sound_icon(volume, muted));
        self.sound_off.set_active(muted);
        let label = if muted {
            gettextrs::gettext("Sound On")
        } else {
            gettextrs::gettext("Sound Off")
        };
        self.sound_off.set_tooltip_text(Some(&label));
        self.sound_off
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.level.set_value(volume);
    }
}

impl Controls {
    /// Disables the sound button for a file with no playable audio (no audio track, or none
    /// this system can decode). The clock tick calls this. Write only changes.
    pub(super) fn show_silent(&self, silent: bool) {
        if silent {
            // `show_sound` sets the icon of the level at each tick.
            self.sound.set_icon_name("audio-volume-muted-symbolic");
        }
        if self.sound.is_sensitive() != silent {
            return;
        }
        self.sound.set_sensitive(!silent);
        let (tooltip, description) = if silent {
            let words = gettextrs::gettext("This video has no sound");
            (words.clone(), words)
        } else {
            (gettextrs::gettext("Sound"), String::new())
        };
        self.sound.set_tooltip_text(Some(&tooltip));
        self.sound
            .update_property(&[gtk::accessible::Property::Description(&description)]);
    }
}

fn set_icon_label(button: &gtk::Button, icon: &str, label: &str) {
    button.set_icon_name(icon);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
}
