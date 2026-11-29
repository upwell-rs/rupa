use rupa_core::config::secret::{self, MASK};

/// Masks secrets in rendered command output.
///
/// Every rendered report passes through it, human and JSON alike, so a
/// driver error that echoes a connection string still shows no password.
/// Each secret is matched in every form
/// [`secret_forms`](rupa_core::config::secret::secret_forms) lists: as
/// written, percent-decoded and JSON-escaped.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    secrets: Vec<String>,
}

impl Redactor {
    /// Masks nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also masks `secret`. An empty secret is ignored.
    pub fn secret(mut self, secret: impl AsRef<str>) -> Self {
        let forms = secret::secret_forms(secret.as_ref());

        if !forms.is_empty() {
            self.secrets.extend(forms);
            self.secrets
                .sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
            self.secrets.dedup();
        }

        self
    }

    /// Also masks every password of `url` that
    /// [`url_passwords`](rupa_core::config::url_passwords) finds, as written
    /// and as a driver decodes it: in its userinfo, in a `password`, `pass`
    /// or `sslpassword` parameter, or in a keyword string.
    pub fn url(self, url: &str) -> Self {
        secret::url_passwords(url)
            .iter()
            .fold(self, |redactor, password| {
                redactor.secret(password.raw()).secret(password.decoded())
            })
    }

    /// `text` with every secret masked.
    pub fn redact(&self, text: &str) -> String {
        let mut text = text.to_owned();

        for secret in &self.secrets {
            text = text.replace(secret.as_str(), MASK);
        }

        text
    }
}

/// `url` with its passwords masked, for showing which target a command used.
pub fn redact_url(url: &str) -> String {
    secret::redact_url(url).into_owned()
}
