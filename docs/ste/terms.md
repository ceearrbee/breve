<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# The terms of this project

Each thing has one name. The words of Matrix and of GNOME are the names of
their things.

This file holds the one approved term for each concept, and the words that it
replaces. It binds the text a user reads: UI strings, metadata, help pages and
the web site. Code, comments, log lines and test names use the words of the
Matrix spec, the SDK and GTK (`user_id`, `avatar`, `homeserver`, `url`,
`event`), as `CONTRIBUTING.md` says under "Comments".

## Technical nouns

These are the words of Matrix and of GNOME. Each is the only name for its
thing.

| Term | Not | Note |
|---|---|---|
| room | channel, chat room | A Matrix room. |
| space | group, folder | A Matrix space, which holds rooms. |
| conversation | chat | A room or a direct message, when either fits. |
| direct message | DM, private chat | Write it in full the first time. |
| buddy list | roster, sidebar, room list | The list beside the conversation. `roster` stays as a module name. |
| thread | sub-conversation | |
| timeline | message list, history feed | |
| composer | input box, message box, editor | |
| expression button | emoji button, picker button | |
| tab | page | An `Adw.TabView` page that holds one room. |
| area | changelog category | A group of the changelog and of the feature list. The names are `AREAS` in `src/domain/changelog.rs`. |
| fix | bug fix, bugfix | A change that repairs a problem. About lists them under Fixed. |
| pane | frame, split view | A part of the main window that holds tabs. Split Right and Split Below make one. |
| view | duplicate tab, clone | A second tab of one room, from Open Another View. It keeps its own place in the log. |
| homeserver | server | The Matrix server. |
| device | session, client | A verified device. |
| session | login | The signed-in state of the application. |
| recovery key | backup key, security key | |
| key backup | backup, online backup | The copy of your room keys on the homeserver. Recovery is the feature that keeps it. |
| reaction | emoji reaction | |
| receipt | read marker, read indicator | A read receipt. |
| skin | style sheet, variant | A CSS refinement of the theme. |
| theme | look | The structural look, with its metrics. |
| density | compactness, spacing mode | |
| error | issue, problem | A condition that the code reports. |
| user | reader | The person who uses the application. A build note calls the developer "you". A reader of a receipt is a person who read the message. |
| failure | breakage | An operation that did not finish. |
| home | dashboard, overview, board | The landing page of the window. |
| unread | new, pending, backlog | A conversation with messages you did not read. |
| mention | ping, highlight, @-mention | A message that names you. |
| notification | alert, notice | A message the desktop shows. |
| notice | bot message, system message | A message of type `m.notice`, which a bot or the homeserver sends. It is not a notification. |
| invite | invitation, request | An offer to join a room or a space. |
| activity | liveness, presence | The time of the last message. Not presence. |
| favorite | favourite, starred room | American spelling, in each string. |
| badge | pill, counter, chip | The count on a row or a tile. |
| rung | section header, band, divider | A group heading in a list. |
| widget | app, integration, add-on | A Matrix widget: a web page that a member attaches to a room. |
| request to join | knock, join request | A person asks to join a room. The spec calls it a knock; the help says so once. `/knock` stays. |
| nickname | alias, custom name, local name | A name you give a person. Only you see it. |
| note | memo, comment, remark | Text you keep about a person. Only you see it. |
| power level | power, rank, permission level | The number that sets what a member can do in a room. |
| owner | creator, founder, super admin | A creator of a room of version 12 or later, with full power. |
| mute | silence, gag, restrict | A person below the level that sends a message. A label names the reach: "Mute in Room", "Unmute in Room". The notification menus keep their own "Mute". |
| ban list | policy list, block list | A room of rules that a moderation bot watches. |
| pin | pinned item, bookmark | A message that stays at hand for each member. The tab of the side panel is Pins. |
| picture | avatar, face | The image of a person or of a room. |
| available | online | The state that you set with the button that shows your name. The other states are away and hidden. |
| hidden | invisible, appear offline | Your state when the homeserver shows you as offline, and Breve sends no typing notice and no public read receipt. |

In text that a person reads, "widget" is always the Matrix sense. GTK also has
widgets, so a comment about a GTK object says "GTK widget". The module name
`widgets` keeps the protocol word, on the precedent of `roster`.

Activity and presence are different things. Activity is a fact about the time of
a message, and this application shows it. Presence is a state of a person. This
application sets your own state, available, away or hidden, and shows the
state of nobody else. Do not write "active now" or "online".

## Technical verbs

| Term | Not |
|---|---|
| open (a room) | load, enter, launch, bring up |
| send | post, submit, fire |
| encrypt | secure, protect |
| verify (a device) | validate, confirm, check, authenticate |
| delete (a sent message) | redact, remove a message |
| sync | refresh, update, poll |
| show | display, render, present, surface |
| run | execute, invoke, launch |
| set | configure, assign, apply |
| make sure that | check that, ensure that, confirm that, verify that |
| join (a room) | accept, enter, come in |
| decline (an invite) | reject, refuse, ignore |
| remove (a person from a room) | kick, eject, expel |
| close (a card) | dismiss, hide, snooze |
| mention (a person) | ping, highlight, at-mention |
| sign in, sign out | log in, log out |
| get (from the homeserver) | load, fetch |

A technical verb stays a verb. Write "the application encrypts the
message", not "message encryption happens".

A technical noun stays a noun. Write "add the room to the space", not "space the room".

## One term for each concept

Each row holds one concept. Use the left column only.

| Use | Not |
|---|---|
| make sure that | ensure, check, verify, confirm, validate |
| settings | config, configuration, options, preferences |
| show | display, render, present, surface |
| run | execute, invoke, launch, fire |
| remove | drop, clear, purge, kill |
| error | issue, problem, trouble |
| failure | breakage, fault |
| open | load, enter, bring up |
| select | choose, pick |
| change | modify, alter, adjust, tweak |

`remove` and `delete` are different: `remove` takes something out of a list, or
a person out of a room (Remove from Room, the `kick` of the protocol), and
`delete` is what happens to a sent message. The Matrix name of that operation is
"redact", and it stays the name in the code. A user sees "delete", as in other
Matrix apps.

## Names of tools

Each tool has one name. A title uses header capitalization; a tooltip, a
row and a shortcut description use the same words in sentence case.

| Tool | Name | Not |
|---|---|---|
| Server search of every room (Ctrl+Shift+F) | Search All Rooms | Search messages, Search the messages of all rooms |
| Search of one room (Ctrl+F) | Search and History (dialog), "Search and history" (button tooltip); its field is "Search this conversation" | Search, Search messages |
| Filter of the buddy list (Ctrl+L) | Search Chats (field, the user's wording: a narrow list cuts off "conversations") | Search conversations, Search the buddy list |
| Quick switcher (Ctrl+K) | Switch Conversation | Find a conversation, Quick switch conversation |
| Filter tile of direct messages | "Direct messages" (tooltip); the list section is Direct Messages | People |
| Filter tile of everything | "All conversations" (tooltip) | All |
| Setup step with the window picture | Overview | Tour |
| Pointer walks of the buddy list, Home and a conversation | Guided Tour | full tour |
| Chapters with examples | Feature Guide | tour |
| Your name and picture | Profile; in one room, Per-Room Profile | room profile, your profile in rooms |
| A separate Breve instance with one account | Profiles | accounts |
| Another person's details | View Profile | Full Profile, Open Profile |
| Keep a message for later | Add to Saved Messages | Save Message |
| Write a file to disk | Save As… | Save Image…, Save File |
| Panel of members, threads, pins and widgets | Side Panel | Members, Threads, Pins; side panels |
| Settings of one room, space or direct message | Room Settings, Space Settings, Conversation Settings | Room Settings in a direct message |
| A second tab of the same conversation | Open in New Tab | Open Another View |
| Attach any file | File… | Any File…, Document… |
| The "+" button of the buddy list | New or join | New conversation |
| Jump from a file, pin or result to its message | Show in Conversation | Open in Log |
| Sign out another device | Sign Out of “{device}”? | Sign Out of This Device? |
| Pointers for one window | walkthrough; the "?" button is "Walkthrough of this window" | walk, window guide, Show me around |

## American spelling

| Write | Not |
|---|---|
| color | colour |
| favorites | favourites |
| behavior | behaviour |
| center | centre |
| recognize | recognise |
| initialize | initialise |

An identifier keeps its name. `roster-identity-colour` and `set_colour` are
Untouchables, so they do not change.

## Untouchables

Leave these exact, even where they break a rule above:

- Code, identifiers, CLI commands, flags and file paths
- GSettings keys, CSS class names, blueprint widget names
- Quoted error messages and log lines
- Product names: Breve, Matrix, GNOME, GTK, libadwaita, Flatpak, Element,
  KLIPY, GIPHY
- A mark that the terms of a provider require keeps its exact words, such as
  "Search KLIPY" and "Powered by GIPHY"
- Numbers with units
