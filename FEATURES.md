<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Features

The Features page in About shows this list, and every build reads it. Each
`## ` heading is an area from `AREAS` in `src/domain/changelog.rs`. The
`Manual:` line under it names the help page, or `page#section`, that Read in
the Manual opens. Each feature is one line starting with `- `. A line starting
with two spaces continues the feature above it.

## Windows and tabs

Manual: conversations#tabs

- Tabs, split panes, and a window for each conversation
- A second view of a conversation that keeps its own scroll position
- Four layouts, from a single window to one window per conversation
- Profiles: several accounts open at once, each with its own settings and
  launcher. Select which one opens when none is named. A Matrix address
  opens in the profile on its homeserver

## Conversations

Manual: conversations

- Threads, replies, reactions, edits, pins and polls
- Search and History, with jump to date, how far back it searched, and when each person joined or left
- Search results open in a view of the conversation at that message, however old it is
- An upgraded room's history, search and pins continue into the old room
- Forward a message to several conversations at once
- Export a conversation as a web page, Markdown, text or JSON
- Syntax highlighting in code blocks, and a name card for each sender

## Composer and media

Manual: composer

- Spellcheck, Markdown, mentions and slash commands
- Emoji with skin tones, GIFs, stickers and web search
- Voice messages at 1x, 1.5x or 2x, a video player and a picture viewer
- Files and Widgets, with a details pane for each file and a list of links

## Buddy list and Home

Manual: buddy-list

- Favorites, direct messages, rooms and spaces, with unread counts
- A buddy list that shrinks to the pictures of the conversations
- The buddy list on either side of the window, and its icon column on either side of the list
- Three dots on a conversation where someone is typing
- Home shows what's waiting for you: requests, people and rooms
- Recent Mentions, grouped by day, with new ones marked

## People and rooms

Manual: people

- Profiles, status lines, and your own nicknames and notes for people
- One person's accounts shown as one person
- Invite several people at once, and answer requests to join
- Join a Room with filters, room details, and a preview of recent messages that stays hidden until you ask
- Room Settings with your room profile and a table of who can change each setting
- Profiles show a person's name and picture in each room
- Room addresses, names on your homeserver, and Manage Your Rooms
- Space pages with their rooms, rooms you can join, people and subspaces
- Before each join, a sheet explains what can happen to your messages

## Security and privacy

Manual: encryption

- Encryption, with history restored from key backup
- Verify devices with emoji or a QR code
- A recovery key, and resetting a lost identity
- Send keys only to verified devices, and media settings that follow your account
- Forgot Password resets your password by email

## Moderation

Manual: moderation

- Remove, ban and mute, with a reason, and a notice when you're removed
- Select several members to remove, ban, mute or unmute together
- Manage a space: people to review across its rooms, as a table or a grid
- Power levels, with a guard so someone can always change them
- Moderation bots and ban lists
- A warning on invites from people banned in your rooms or on a ban list

## Look and size

Manual: appearance

- Skins, accent color, font, density and four message styles
- Zoom and appearance for each room
- Animated pictures of people and rooms, with a switch to stop them
- High contrast, reduced motion and interface size follow the system settings

## Widgets and calls

Manual: panels

- Room and account widgets, with consent for each request
- Widgets in the conversation: at the top, beside the messages, in the side panel or in a separate window
- Your account's sticker picker in the expression button
- See who's in a call, and open the call in your browser

## Help and About

Manual: getting-started

- A quick start or a full tour, with examples and a pointer to each control
- A first steps card that checks itself off
- The manual, in a Breve window
