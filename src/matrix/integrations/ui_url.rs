//! Manager page URL with Element's (Scalar) query. It carries `scalar_token`, `room_id`,
//! `room_name` and `theme`. The URL holds the token and never reaches the log.

use matrix_sdk::ruma::RoomId;

use super::discovery::{same_host, secure_url, Manager};
use super::token::Token;
use super::Error;

pub(crate) fn manager_page(
    manager: &Manager,
    token: &Token,
    room: &RoomId,
    room_name: &str,
    theme: &str,
) -> Result<String, Error> {
    let base = secure_url(&manager.ui_url).ok_or(Error::Insecure)?;
    // The consent names only the API host. The UI host must match it.
    if !same_host(&manager.api_url, &base) {
        return Err(Error::Insecure);
    }
    let mut url = url::Url::parse(&base).map_err(|_| Error::Insecure)?;
    url.query_pairs_mut()
        .append_pair("scalar_token", token.expose())
        .append_pair("room_id", room.as_str())
        .append_pair("room_name", room_name)
        .append_pair("theme", theme);
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::room_id;

    fn manager(ui: &str) -> Manager {
        Manager {
            api_url: "https://im.example/api".to_owned(),
            ui_url: ui.to_owned(),
            home: false,
        }
    }

    fn pairs(url: &str) -> Vec<(String, String)> {
        url::Url::parse(url)
            .expect("an address")
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    #[test]
    fn start_page_carries_room_token() {
        let token = Token::new("t&k=1".to_owned());
        let url = manager_page(
            &manager("https://im.example/ui/"),
            &token,
            room_id!("!r:example.org"),
            "Room & Co",
            "dark",
        )
        .expect("an address");
        assert!(url.starts_with("https://im.example/ui?"));
        assert_eq!(
            pairs(&url),
            [
                ("scalar_token".to_owned(), "t&k=1".to_owned()),
                ("room_id".to_owned(), "!r:example.org".to_owned()),
                ("room_name".to_owned(), "Room & Co".to_owned()),
                ("theme".to_owned(), "dark".to_owned()),
            ]
        );
    }

    #[test]
    fn insecure_page_gets_no_token() {
        let token = Token::new("t".to_owned());
        let page = manager_page(
            &manager("http://im.example/ui"),
            &token,
            room_id!("!r:example.org"),
            "R",
            "light",
        );
        assert_eq!(page, Err(Error::Insecure));
    }

    #[test]
    fn other_host_page_no_token() {
        let page = manager_page(
            &manager("https://other.example/ui"),
            &Token::new("t".to_owned()),
            room_id!("!r:example.org"),
            "R",
            "light",
        );
        assert_eq!(page, Err(Error::Insecure));
    }

    #[test]
    fn query_of_manager_stays() {
        let token = Token::new("t".to_owned());
        let url = manager_page(
            &manager("https://im.example/ui?v=2"),
            &token,
            room_id!("!r:example.org"),
            "R",
            "light",
        )
        .expect("an address");
        assert_eq!(pairs(&url)[0], ("v".to_owned(), "2".to_owned()));
    }
}
