//! Only explicit formats and nearby context count. Random-looking strings, hashes,
//! source code and bare numbers are not sufficient evidence of a credential.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExcludedApp {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ClipboardPrivacy {
    pub paused: bool,
    pub credentials: bool,
    pub codes: bool,
    pub identifiers: bool,
    pub contacts: bool,
    pub excluded_apps: Vec<ExcludedApp>,
}

impl Default for ClipboardPrivacy {
    fn default() -> Self {
        Self {
            paused: false,
            credentials: true,
            codes: true,
            identifiers: true,
            contacts: false,
            excluded_apps: Vec::new(),
        }
    }
}

impl ClipboardPrivacy {
    pub fn excludes(&self, id: &str) -> bool {
        self.excluded_apps.iter().any(|app| {
            if cfg!(windows) {
                app.id.eq_ignore_ascii_case(id)
            } else {
                app.id == id
            }
        })
    }

    pub fn blocks_text(&self, text: &str) -> bool {
        self.paused
            || (self.credentials && credentials(text))
            || (self.codes && CODE.is_match(text))
            || (self.identifiers && identifiers(text))
            || (self.contacts && CONTACT.is_match(text))
    }
}

static KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----[\r\n ]+[A-Za-z0-9+/]{20,}",
        r"|(?-u:\b)(?:gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{60,}",
        r"|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[a-zA-Z0-9-]{24,}",
        r"|sk-(?:proj-|ant-)?[a-zA-Z0-9_-]{32,}|[sr]k_live_[a-zA-Z0-9]{20,}",
        r"|AIza[0-9A-Za-z_-]{35}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]{16,})",
        r"(?-u:\b)"
    ))
    .unwrap()
});

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)(?:(?:^|[^a-z0-9])(?:password|passwd|passphrase|pwd|(?:access[_-]?|refresh[_-]?|auth[_-]?)?token|api[_-]?key|(?:client[_-]?)?secret(?:[_-]?access)?(?:[_-]?key)?)["']?[ \t]*[:=][ \t]*"#,
        r#"|((?-u:\b)(?:mysql|mariadb)(?-u:\b)[^\r\n;&|]{0,180}?[ \t]-p"#,
        r#"|(?:-u|--user)[ \t]+["']?[^:\s]+:|--(?:password|token|api-key|client-secret)[ \t]+|(?-u:\b)authorization[ \t]*:[ \t]*(?:bearer|basic)[ \t]+|(?:密码|口令)(?:是|为)?[ \t]*[:：=][ \t]*))"#,
        r#"(["']?)([^\s"'\x60,;{}()<>]+)"#
    )).unwrap()
});

static URL_PASSWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[a-zA-Z][a-zA-Z0-9+.-]{1,15}://[^/\s:@]*:([^/\s@]+)@").unwrap());

fn placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("example")
        || lower.starts_with("sk-example")
        || lower.ends_with("example")
        || lower.contains("placeholder")
        || lower.starts_with("your_")
        || lower.starts_with("your-")
        || lower.starts_with("dummy")
        || lower.starts_with("replace_me")
        || lower.starts_with("redacted")
        || lower.contains("xxxxxxxx")
        || lower.starts_with("process.env.")
        || lower.starts_with("os.environ")
        || lower.starts_with("import.meta.env.")
        || matches!(
            lower.as_str(),
            "yourapikey" | "yourtoken" | "changeme" | "string" | "undefined"
        )
        || value.starts_with(['$', '%', '*', '<', '['])
}

fn credentials(text: &str) -> bool {
    if KEY.find_iter(text).any(|m| !placeholder(m.as_str())) {
        return true;
    }
    if URL_PASSWORD.captures_iter(text).any(|m| {
        let host = &text[m.get(0).unwrap().end()..];
        !placeholder(&m[1])
            && !(m[1].eq_ignore_ascii_case("password")
                && matches!(
                    host.split(['/', ':', '?', '#', '"', '\'']).next(),
                    Some("example.com" | "example.org" | "example.net")
                ))
    }) {
        return true;
    }
    SECRET.captures_iter(text).any(|m| {
        let value = m.get(3).unwrap();
        let s = value.as_str();
        if s.len() < 6 || placeholder(s) || text[value.end()..].starts_with('(') {
            return false;
        }
        // Unquoted references like config.password and TOKEN_ENV are frequent in code.
        if m.get(1).is_some() || !m[2].is_empty() {
            return true;
        }
        if s.starts_with("++") || s.starts_with("--") || s.starts_with("=>") {
            return false;
        }
        if (s.contains('.') || s.contains("::"))
            && s.bytes()
                .all(|b| b.is_ascii_alphabetic() || matches!(b, b'.' | b'_' | b':'))
        {
            return false;
        }
        // A direct password assignment in a shell or a .env file can be all letters.
        let prefix = &text[m.get(0).unwrap().start()..value.start()];
        if prefix.to_ascii_lowercase().ends_with("password=")
            && s.bytes().all(|b| b.is_ascii_lowercase())
            && !matches!(s, "password" | "passwd" | "secret")
        {
            return true;
        }
        s.bytes()
            .any(|b| b.is_ascii_digit() || !b.is_ascii_alphanumeric() && b != b'_')
    })
}

static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:验证码|动态码|动态口令|校验码|一次性密码|(?-u:\b)(?:otp|2fa|verification code|security code|one[ -]time (?:password|code)|login code)(?-u:\b))",
        r"[ \t]*(?:为|是|is)?[ \t:：=-]*(?:[0-9]{3}[ -][0-9]{3}|[0-9]{4,8})(?:$|[^0-9a-z_])",
        r"|(?:^|[^0-9a-z_])[0-9]{4,8}\s*(?:是您?的?(?:验证码|动态码)|is (?:your |the )(?:[a-z]+ )?(?:otp|verification code|security code|login code))",
        r"|输入[ \t]*[0-9]{4,8}[ \t]*(?:以|即可)?完成(?:登录|验证|注册)",
        r"|(?-u:\b)code[ :]+[0-9]{4,8}[. !-]+(?:do not|never) share"
    )).unwrap()
});

static CONTACT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b|(?:^|[^0-9])(?:\+?86[ -]?)?1[3-9][0-9][ -]?[0-9]{4}[ -]?[0-9]{4}(?:$|[^0-9])"
    ).unwrap()
});

static ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?-u:\b)[1-9][0-9]{5}(?:19|20)[0-9]{2}(?:0[1-9]|1[012])(?:0[1-9]|[12][0-9]|3[01])[0-9]{3}[0-9Xx](?-u:\b)"
    ).unwrap()
});

static NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?-u:\b)(?:[34562][0-9]{12,18}|[34562][0-9]{3}(?:[- ][0-9]{4}){3}|3[47][0-9]{2}[- ][0-9]{6}[- ][0-9]{5})(?-u:\b)"
    ).unwrap()
});

fn identifiers(text: &str) -> bool {
    if ID.find_iter(text).any(|m| {
        let s = m.as_str().as_bytes();
        const W: [usize; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
        let sum: usize = s
            .iter()
            .zip(W)
            .map(|(&b, w)| usize::from(b - b'0') * w)
            .sum();
        b"10X98765432"[sum % 11] == s[17].to_ascii_uppercase()
    }) {
        return true;
    }
    NUMBERS.find_iter(text).any(|m| {
        let s = m.as_str().as_bytes();
        // Restrict Luhn to common issuer prefixes and lengths. Avoid timestamps,
        // monotonically increasing IDs and runs of identical digits.
        let count = s.iter().filter(|b| b.is_ascii_digit()).count();
        if !matches!(
            (s[0], s[1], count),
            (b'4', _, 13 | 16 | 19)
                | (b'3', b'4' | b'7', 15)
                | (b'5', b'1'..=b'5', 16)
                | (b'2', b'2'..=b'7', 16)
                | (b'6', b'0' | b'2' | b'4' | b'5', 16..=19)
        ) || s.iter().all(|b| *b == s[0])
        {
            return false;
        }
        let sum: u32 = s
            .iter()
            .rev()
            .filter(|b| b.is_ascii_digit())
            .enumerate()
            .map(|(i, b)| {
                let d = u32::from(b - b'0') * (1 + (i % 2) as u32);
                if d > 9 {
                    d - 9
                } else {
                    d
                }
            })
            .sum();
        sum.is_multiple_of(10)
    })
}

#[cfg(test)]
#[path = "privacy_tests.rs"]
mod tests;
