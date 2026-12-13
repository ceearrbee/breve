use adw::subclass::prelude::*;
use glib::prelude::*;
use matrix_sdk::Room;

use super::RoomObject;

const CALL_RECHECK_SECS: u32 = 60;

impl RoomObject {
    /// Re-reads every minute during a call. An expiring membership sends no sync event.
    pub(super) fn read_call(&self, room: &Room) {
        let in_call =
            u32::try_from(crate::matrix::call_participants(room).len()).unwrap_or(u32::MAX);
        if self.call_count() != in_call {
            self.set_call_count(in_call);
        }
        let armed = self.imp().call_recheck.borrow().is_some();
        if !arms_recheck(in_call, armed) {
            return;
        }
        let weak = self.downgrade();
        let id = glib::timeout_add_seconds_local_once(CALL_RECHECK_SECS, move || {
            let Some(obj) = weak.upgrade() else {
                return;
            };
            obj.imp().call_recheck.replace(None);
            if let Some(room) = obj.room() {
                obj.read_call(&room);
            }
        });
        self.imp().call_recheck.replace(Some(id));
    }
}

fn arms_recheck(in_call: u32, armed: bool) -> bool {
    in_call > 0 && !armed
}

#[cfg(test)]
mod tests {
    #[test]
    fn call_recheck_armed_once() {
        use super::arms_recheck;
        assert!(!arms_recheck(0, false));
        assert!(arms_recheck(2, false));
        assert!(!arms_recheck(2, true));
        assert!(!arms_recheck(0, true));
    }
}
