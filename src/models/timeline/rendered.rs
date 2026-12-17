use super::*;

impl super::TimelineItemObject {
    /// Markdown of the formatted body so an edit keeps its formatting, or the plain body if there
    /// is none. Rendering takes `html_source`, which is why this reads the HTML from the SDK item.
    pub(crate) fn edit_text(&self) -> String {
        let html = self.imp().item.borrow().as_ref().and_then(|item| {
            item.as_event()
                .and_then(|event| event.content().as_message().and_then(message_html))
        });
        html.map(|html| markup::html_to_markdown(&html))
            .filter(|markdown| !markdown.is_empty())
            .unwrap_or_else(|| self.body())
    }

    /// Only text messages and emotes, with the text an edit starts from.
    pub(crate) fn typed_message(&self) -> Option<super::mapping::TypedMessage> {
        let msgtype = self.imp().item.borrow().as_ref().and_then(|item| {
            item.as_event()
                .and_then(|event| event.content().as_message().map(|m| m.msgtype().clone()))
        })?;
        super::mapping::typed_message(&msgtype, self.edit_text())
    }

    /// Pango markup of the body, computed on first read. Empty for plain text.
    pub(crate) fn rendered_markup(&self) -> String {
        self.ensure_markup_computed();
        self.body_markup()
    }

    /// Markup with each spoiler shown. Empty if there is no spoiler.
    pub(crate) fn rendered_markup_revealed(&self) -> String {
        self.ensure_markup_computed();
        self.body_markup_revealed()
    }

    pub(crate) fn rendered_avatars(&self, revealed: bool) -> Vec<markup::MentionAvatar> {
        self.ensure_markup_computed();
        if revealed {
            self.imp().body_avatars_revealed.borrow().clone()
        } else {
            self.imp().body_avatars.borrow().clone()
        }
    }

    /// Quote as Pango markup. [`Self::rendered_markup`] holds the rest of the message.
    pub(crate) fn rendered_quote(&self) -> String {
        self.ensure_markup_computed();
        self.quote_markup()
    }

    pub(crate) fn rendered_quote_revealed(&self) -> String {
        self.ensure_markup_computed();
        self.quote_markup_revealed()
    }

    /// May be cut for a long message; [`Self::body`] stays complete, for copying.
    pub(crate) fn shown_body(&self) -> String {
        self.ensure_markup_computed();
        self.imp()
            .body_cut
            .borrow()
            .clone()
            .unwrap_or_else(|| self.body())
    }

    pub(crate) fn body_clamped(&self) -> bool {
        self.ensure_markup_computed();
        self.imp().body_clamped.get()
    }

    /// Renders the HTML of the SDK item again, for a new light, dark or contrast look. A redraw
    /// drops the selection, so a row with the same colors draws nothing.
    pub(crate) fn recolor(&self) {
        let imp = self.imp();
        let (bound, rendered) = (imp.row_binds.get() > 0, imp.markup_computed.get());
        if !bound && !rendered {
            return;
        }
        let html = imp.item.borrow().as_ref().and_then(|item| {
            let message = item.as_event()?.content().as_message()?;
            message_html(message).or_else(|| attachment_line(message)?.1)
        });
        if html.is_none() {
            return;
        }
        let shown = || {
            [
                self.rendered_markup(),
                self.rendered_markup_revealed(),
                self.rendered_quote(),
                self.rendered_quote_revealed(),
            ]
        };
        // A receipt drops the markup that a row still shows, so there is nothing to compare.
        let before = rendered.then(shown);
        imp.html_source.replace(html);
        self.clear_rendered_markup();
        imp.markup_computed.set(false);
        // An item that no row shows renders at its next bind.
        if bound && before.is_none_or(|before| before != shown()) {
            self.set_revision(self.revision().wrapping_add(1));
        }
    }

    pub(crate) fn show_full_message(&self) {
        let imp = self.imp();
        imp.show_full.set(true);
        if !imp.body_clamped.get() {
            return;
        }
        self.clear_rendered_markup();
        imp.markup_computed.set(false);
    }

    // Renders HTML to Pango markup, or links the plain body. Runs once, on first read.
    fn ensure_markup_computed(&self) {
        if self.imp().markup_computed.replace(true) {
            return;
        }
        // Take the HTML. Nothing reads it after the render, and an edit sets it again.
        // Change detection uses `edited_ms`, not this.
        let html = self.imp().html_source.take();
        let lead = self.imp().attachment_lead.borrow().clone();
        let capped = !self.imp().show_full.get();
        let full = self.body();
        let cut = if capped {
            markup::clamp_plain(&full)
        } else {
            None
        };
        let mut clamped = cut.is_some();
        let shown = cut.clone().unwrap_or(full);
        self.imp().body_cut.replace(cut);
        if let Some(lead) = lead {
            clamped |= self.compute_attachment_markup(&shown, &lead, html.as_deref(), capped);
        } else if let Some(html) = &html {
            clamped |= self.compute_html_markup(html, capped);
        } else {
            self.compute_plain_markup(&shown);
        }
        self.imp().body_clamped.set(clamped);
        // Keep the HTML so the full message can render again if the user asks for it.
        if clamped {
            self.imp().html_source.replace(html);
        }
    }

    // Splits the quote into a separate block. Returns whether a cap cut the message.
    fn compute_html_markup(&self, html: &str, capped: bool) -> bool {
        let render = |revealed| {
            if capped {
                markup::html_to_body(html, revealed)
            } else {
                markup::html_to_body_full(html, revealed)
            }
        };
        let body = render(false);
        let clamped = body.clamped;
        self.imp().body_avatars.replace(body.mention_avatars);
        self.set_body_markup(body.markup);
        self.set_quote_markup(body.quote);
        self.set_quote_leads(body.quote_leads);
        if html.contains("data-mx-spoiler") {
            let revealed = render(true);
            self.imp()
                .body_avatars_revealed
                .replace(revealed.mention_avatars);
            self.set_body_markup_revealed(revealed.markup);
            self.set_quote_markup_revealed(revealed.quote);
        }
        clamped
    }

    // The markup of a message with no HTML. A plain-text quote (`> the words`) becomes a separate
    // block, as in the HTML path. Splitting here gives both paths one rule and keeps the quote
    // marker out of links.
    fn compute_plain_markup(&self, plain: &str) {
        let (rest, quote, leads) = markup::strip_plain_quotes(plain);
        if quote.is_empty() {
            if let Some(markup) = markup::linkify_plain(plain) {
                self.set_body_markup(markup);
            }
        } else {
            self.set_quote_markup(markup::linkify_or_escape(&quote));
            self.set_quote_leads(leads);
            self.set_body_markup(markup::linkify_or_escape(&rest));
        }
    }

    // The escaped lead, then the caption with its links. `None` if there is no caption. The row
    // then shows the plain line. `body` is the line as the row shows it. Returns whether a cap
    // cut the caption.
    fn compute_attachment_markup(
        &self,
        body: &str,
        lead: &str,
        html: Option<&str>,
        capped: bool,
    ) -> bool {
        let caption = body
            .strip_prefix(lead)
            .unwrap_or(body)
            .trim_start_matches('\n');
        let (caption_markup, clamped) = match html {
            Some(html) => {
                let (markup, clamped) = markup::caption_to_pango(html, capped);
                (Some(markup), clamped)
            }
            None => (markup::linkify_plain(caption), false),
        };
        let Some(caption_markup) = caption_markup.filter(|markup| !markup.is_empty()) else {
            return clamped;
        };
        let mut line = glib::markup_escape_text(lead).to_string();
        if !lead.is_empty() {
            line.push('\n');
        }
        line.push_str(&caption_markup);
        self.set_body_markup(line);
        clamped
    }

    pub(super) fn clear_rendered_markup(&self) {
        let imp = self.imp();
        self.set_body_markup(String::new());
        self.set_body_markup_revealed(String::new());
        imp.body_avatars.take();
        imp.body_avatars_revealed.take();
        self.set_quote_markup(String::new());
        self.set_quote_markup_revealed(String::new());
        self.set_quote_leads(false);
        imp.body_cut.take();
        imp.body_clamped.set(false);
    }
}
