//! Finding and masking the passwords in connection strings.
//!
//! [`url_passwords`] finds every span a driver could read as a password, the
//! way the drivers parse:
//!
//! - In a URL's userinfo, as the `url` crate does (sqlx, the `mysql` crate):
//!   the authority ends at the first `/`, `?` or `#`, and the userinfo at
//!   the last `@` before it.
//! - Also as tokio-postgres does (like libpq): the userinfo ends at the
//!   first `@` anywhere, so `postgres://app:pa/ss@db/app` has the password
//!   `pa/ss`. This reading applies to every scheme: a URL the `url` crate
//!   refuses can still be echoed by the error that refuses it. It can mask
//!   more than a password (`mysql://db:3306/app?user=a@corp` masks from
//!   `3306`), never less.
//! - In a `password`, `pass` or `sslpassword` query parameter, up to the
//!   next `&`.
//! - In a keyword string (`host=db password = 'two words'`) as
//!   tokio-postgres reads one: whitespace may surround `=`, a value is
//!   single-quoted or runs to the next unescaped whitespace, and a backslash
//!   escapes the next character.
//!
//! Where the parsers disagree, every reading is reported, so masking covers
//! the password whichever driver connects. [`redact_url`] masks those spans
//! in place; [`secret_forms`] lists how one secret can appear in other text,
//! for masking driver errors that echo it.

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

/// What a masked password is replaced with.
pub const MASK: &str = "***";

/// Parameter keys whose values are credentials, compared ignoring ASCII case
/// (see [`is_password_param`]).
pub const PASSWORD_KEYS: [&str; 3] = ["password", "pass", "sslpassword"];

/// How a password span is encoded in its connection string.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    /// Percent-encoded userinfo.
    Percent,
    /// A query value: percent-encoded, and `+` is a space for form decoders.
    Query,
    /// A keyword value: a backslash escapes the next character.
    Backslash,
}

/// A password found in a connection string by [`url_passwords`].
///
/// `Debug` shows only its position, never the password.
#[derive(Clone, PartialEq, Eq)]
pub struct UrlPassword<'url> {
    url: &'url str,
    span: Range<usize>,
    encoding: Encoding,
}

impl<'url> UrlPassword<'url> {
    /// The byte range of the password in the connection string.
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    /// The password as written in the connection string.
    pub fn raw(&self) -> &'url str {
        &self.url[self.span.clone()]
    }

    /// The password a driver sends: percent-decoded in a URL (`+` as a space
    /// in a query value), backslash escapes removed in a keyword string. A
    /// decoding that is not UTF-8 leaves the password as written.
    pub fn decoded(&self) -> Cow<'url, str> {
        let raw = self.raw();

        match self.encoding {
            Encoding::Percent => percent_decode(raw),
            Encoding::Query if raw.contains('+') => {
                Cow::Owned(percent_decode(&raw.replace('+', " ")).into_owned())
            }
            Encoding::Query => percent_decode(raw),
            Encoding::Backslash => unescape(raw),
        }
    }
}

impl fmt::Debug for UrlPassword<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UrlPassword")
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

/// Every password span in the connection URL or keyword string `url`; see
/// the [module docs](self) for how each driver's reading is covered. Spans
/// may overlap where the parsers disagree.
pub fn url_passwords(url: &str) -> Vec<UrlPassword<'_>> {
    let mut found = Vec::new();

    match url.find("://") {
        Some(at) => {
            let start = at + 3;

            userinfo(url, start, &mut found);
            query(url, start, &mut found);
        }
        None => keywords(url, &mut found),
    }

    found.dedup_by(|a, b| a.span == b.span);

    found
}

/// `url` with every password span from [`url_passwords`] replaced by
/// [`MASK`], borrowed unchanged when it has none.
pub fn redact_url(url: &str) -> Cow<'_, str> {
    let mut spans: Vec<_> = url_passwords(url).iter().map(UrlPassword::span).collect();

    if spans.is_empty() {
        return Cow::Borrowed(url);
    }

    spans.sort_by_key(|span| span.start);

    let mut redacted = String::with_capacity(url.len());
    let mut written = 0;

    for span in spans {
        if span.end <= written {
            continue;
        }

        redacted.push_str(&url[written..span.start.max(written)]);

        if span.start >= written {
            redacted.push_str(MASK);
        }

        written = span.end;
    }

    redacted.push_str(&url[written..]);

    Cow::Owned(redacted)
}

/// The forms in which `secret` can appear in text: as written, with its
/// `%XX` escapes decoded, with those escapes in lower and in upper case hex
/// (a driver or proxy may normalize `%2f` to `%2F`), and each of those
/// JSON-escaped. Empty for an empty secret; may repeat a form.
pub fn secret_forms(secret: &str) -> Vec<String> {
    let mut forms = Vec::new();

    if secret.is_empty() {
        return forms;
    }

    let plain = [
        Cow::Borrowed(secret),
        percent_decode(secret),
        escapes_in_case(secret, false),
        escapes_in_case(secret, true),
    ];

    for form in plain {
        let escaped = serde_json::to_string(form.as_ref()).expect("a string serializes");

        forms.push(escaped[1..escaped.len() - 1].to_owned());
        forms.push(form.into_owned());
    }

    forms
}

/// Adds the userinfo password of the URL whose authority begins at `start`.
fn userinfo<'url>(url: &'url str, start: usize, found: &mut Vec<UrlPassword<'url>>) {
    let rest = &url[start..];
    let authority = rest.find(['/', '?', '#']).map_or(rest, |end| &rest[..end]);

    if let Some(at) = authority.rfind('@') {
        password_in(url, start, start + at, found);
    }

    if let Some(at) = rest.find('@') {
        password_in(url, start, start + at, found);
    }
}

/// Adds the password of the userinfo `url[start..end]`: what follows its
/// first `:`, when not empty.
fn password_in<'url>(url: &'url str, start: usize, end: usize, found: &mut Vec<UrlPassword<'url>>) {
    if let Some(colon) = url[start..end].find(':')
        && start + colon + 1 < end
    {
        found.push(UrlPassword {
            url,
            span: start + colon + 1..end,
            encoding: Encoding::Percent,
        });
    }
}

/// Adds every password parameter after a `?`, `&` or `;` at or past `start`:
/// its value runs to the next `&`, as tokio-postgres reads it (which keeps a
/// `#` the `url` crate would end the query at).
fn query<'url>(url: &'url str, start: usize, found: &mut Vec<UrlPassword<'url>>) {
    let delimiters = url[start..]
        .match_indices(['?', '&', ';'])
        .map(|(index, _)| start + index + 1);

    for key_start in delimiters {
        let rest = &url[key_start..];
        let end = rest.find('&').map_or(url.len(), |end| key_start + end);
        let Some(equals) = url[key_start..end].find('=') else {
            continue;
        };
        let value = key_start + equals + 1;

        if is_password_key(&percent_decode(&url[key_start..key_start + equals])) && value < end {
            found.push(UrlPassword {
                url,
                span: value..end,
                encoding: Encoding::Query,
            });
        }
    }
}

/// Adds every password in the keyword string `url`. Unlike tokio-postgres,
/// it skips what it cannot parse rather than stopping, so a malformed string
/// still has its password masked.
fn keywords<'url>(url: &'url str, found: &mut Vec<UrlPassword<'url>>) {
    let mut keywords = Keywords { url, at: 0 };

    while let Some((keyword, value)) = keywords.next_parameter() {
        if is_password_key(keyword) && !value.is_empty() {
            found.push(UrlPassword {
                url,
                span: value,
                encoding: Encoding::Backslash,
            });
        }
    }
}

/// Whether a connection parameter named `key` carries a credential, as
/// [`url_passwords`] decides for a URL query: one of [`PASSWORD_KEYS`],
/// ignoring ASCII case and surrounding whitespace, as written or
/// percent-decoded. For masking parameters kept apart from a URL, such as a
/// configuration's query-parameter map.
pub fn is_password_param(key: &str) -> bool {
    is_password_key(key) || is_password_key(&percent_decode(key))
}

/// Whether `key` names a credential parameter.
fn is_password_key(key: &str) -> bool {
    PASSWORD_KEYS
        .iter()
        .any(|password| key.trim().eq_ignore_ascii_case(password))
}

/// A cursor over a keyword string, `key = value` pairs separated by
/// whitespace.
struct Keywords<'url> {
    url: &'url str,
    at: usize,
}

impl<'url> Keywords<'url> {
    /// The next keyword and the span of its value (empty when it has none),
    /// or `None` at the end.
    fn next_parameter(&mut self) -> Option<(&'url str, Range<usize>)> {
        self.skip_whitespace();

        let start = self.at;

        self.at += self.rest().find(|c: char| c.is_whitespace() || c == '=')?;

        let keyword = &self.url[start..self.at];

        self.skip_whitespace();

        if !self.rest().starts_with('=') {
            return Some((keyword, self.at..self.at));
        }

        self.at += 1;
        self.skip_whitespace();

        Some((keyword, self.value()))
    }

    /// Reads a value, quoted or plain, and returns its span without quotes.
    fn value(&mut self) -> Range<usize> {
        let quoted = self.rest().starts_with('\'');

        if quoted {
            self.at += 1;
        }

        let start = self.at;
        let mut escaped = false;
        let end = self
            .rest()
            .char_indices()
            .find(|&(_, c)| {
                let ends = !escaped && if quoted { c == '\'' } else { c.is_whitespace() };

                escaped = !escaped && c == '\\';

                ends
            })
            .map_or(self.url.len(), |(index, _)| start + index);

        self.at = end;

        if quoted && self.at < self.url.len() {
            self.at += 1;
        }

        start..end
    }

    fn rest(&self) -> &'url str {
        &self.url[self.at..]
    }

    fn skip_whitespace(&mut self) {
        self.at = self
            .rest()
            .find(|c: char| !c.is_whitespace())
            .map_or(self.url.len(), |offset| self.at + offset);
    }
}

/// `text` with `%XX` escapes decoded, or as written if they are not UTF-8.
fn percent_decode(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }

    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match escape_at(text, index) {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }

    String::from_utf8(decoded).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// `text` with the hex digits of its `%XX` escapes in upper or lower case.
fn escapes_in_case(text: &str, upper: bool) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }

    let mut cased = String::with_capacity(text.len());
    let mut written = 0;

    for (index, _) in text.match_indices('%') {
        if index < written || escape_at(text, index).is_none() {
            continue;
        }

        let hex = text[index + 1..index + 3].chars().map(|digit| {
            if upper {
                digit.to_ascii_uppercase()
            } else {
                digit.to_ascii_lowercase()
            }
        });

        cased.push_str(&text[written..=index]);
        cased.extend(hex);

        written = index + 3;
    }

    cased.push_str(&text[written..]);

    Cow::Owned(cased)
}

/// The byte a `%XX` escape at `index` of `text` encodes.
fn escape_at(text: &str, index: usize) -> Option<u8> {
    (text.as_bytes().get(index) == Some(&b'%'))
        .then(|| text.get(index + 1..index + 3))
        .flatten()
        .filter(|hex| hex.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .and_then(|hex| u8::from_str_radix(hex, 16).ok())
}

/// `text` with each backslash escape replaced by the character it escapes.
fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }

    let mut unescaped = String::with_capacity(text.len());
    let mut chars = text.chars();

    while let Some(c) = chars.next() {
        match c {
            '\\' => unescaped.extend(chars.next()),
            c => unescaped.push(c),
        }
    }

    Cow::Owned(unescaped)
}
