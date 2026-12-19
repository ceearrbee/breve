//! Answer to a knock, shared by the Requests window and the banner over the member list.

use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

/// `invite` lets the knocking user in. The other answer is a kick, which is how the spec refuses
/// a knock. On success `settled` gets `owner`, held weak across the request, and whether a
/// request went out (`false`: someone answered first).
pub(super) fn connect_knock_response<W: glib::object::ObjectType>(
    button: &gtk::Button,
    owner: &W,
    room: &Room,
    user_id: &OwnedUserId,
    invite: bool,
    settled: impl Fn(&W, bool) + 'static,
) {
    let (room, user_id) = (room.clone(), user_id.clone());
    super::connect_response_click(
        button,
        owner,
        move || {
            let (room, user_id) = (room.clone(), user_id.clone());
            async move {
                if invite {
                    crate::matrix::accept_knock(&room, &user_id)
                        .await
                        .map(|()| true)
                } else {
                    crate::matrix::withdraw(&room, &user_id).await
                }
            }
        },
        settled,
        if invite {
            "letting a knocking person in failed"
        } else {
            "refusing a knock failed"
        },
    );
}
