<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# Security

## Reporting a vulnerability

Don't report security problems on the public issue tracker. Instead,
use either:

- GitHub's private vulnerability reporting: open the repository's Security tab
  and select **Report a vulnerability**.
- Email to `hello@breve.im`.

Include:

- The version. The copy button next to the version in About copies it.
- What an attacker can do, and what they need first.
- Steps to reproduce the problem.

Don't attach logs made with `BREVE_LOG_UNSAFE=1`. They can contain keys and
message text.

## What happens next

The maintainer replies as soon as possible and lets you know once a fix is
public. With your permission, the release notes credit you.

## Supported versions

Fixes go into the newest release and the `main` branch. Older releases don't
get fixes.

## Scope

In scope is the code in this repository: session storage, logs, message HTML,
links and `matrix:` addresses, media and attachments, and notifications.

Out of scope:

- `matrix-rust-sdk` and `vodozemac`, which implement the protocol and the
  cryptography. Report problems in them under the
  [Matrix.org security disclosure policy](https://matrix.org/security-disclosure-policy/).
- Homeservers. Report problems to the homeserver's operator.
