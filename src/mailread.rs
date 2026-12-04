//! The mail catcher's mails read (see `crate::mailbox`): parsed from their file, as the Dev category
//! shows them (`ui::shell::mailpage`).

use mail_parser::{MessageParser, MimeHeaders};

use crate::mailbox::{self, Summary};
use crate::mailhtml::{self, Block};

/// What the HTML and source tabs show at most (a huge mail would freeze the window).
const SHOWN_MAX: usize = 400_000;

pub(crate) struct Attachment {
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) cid: Option<String>,
    pub(crate) bytes: Vec<u8>,
    /// Shown in the mail (an image it refers to), not a file joined.
    pub(crate) inline: bool,
}

/// The mail shown, read once.
pub(crate) struct Opened {
    pub(crate) id: String,
    pub(crate) subject: String,
    pub(crate) from: String,
    pub(crate) to: Vec<String>,
    pub(crate) cc: Vec<String>,
    pub(crate) reply_to: Vec<String>,
    pub(crate) date: String,
    pub(crate) envelope: Vec<String>,
    pub(crate) html: Option<String>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) text: Option<String>,
    pub(crate) headers: String,
    pub(crate) source: String,
    pub(crate) attachments: Vec<Attachment>,
}

/// A mail read from its file.
pub(crate) fn read(summary: &Summary) -> Option<Opened> {
    Some(read_raw(summary, &mailbox::raw(&summary.id)?))
}

fn read_raw(summary: &Summary, raw: &[u8]) -> Opened {
    let lossy = String::from_utf8_lossy(&raw);
    let head_end = lossy.find("\r\n\r\n").or_else(|| lossy.find("\n\n")).unwrap_or(lossy.len());
    let headers = lossy[..head_end].to_owned();
    let source = clip(&lossy);
    let local = |ts: i64| chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M:%S").to_string()).unwrap_or_default();
    let mut opened = Opened {
        id: summary.id.clone(),
        subject: summary.subject.clone(),
        from: summary.from.clone(),
        to: Vec::new(),
        cc: Vec::new(),
        reply_to: Vec::new(),
        date: local(summary.received),
        envelope: summary.to.clone(),
        html: None,
        blocks: Vec::new(),
        text: None,
        headers,
        source,
        attachments: Vec::new(),
    };
    let Some(message) = MessageParser::default().parse(raw) else {
        opened.text = Some(lossy.into_owned());
        opened.blocks = mailhtml::from_text(opened.text.as_deref().unwrap_or_default());
        return opened;
    };
    opened.to = mailbox::format_address(message.to());
    opened.cc = mailbox::format_address(message.cc());
    opened.reply_to = mailbox::format_address(message.reply_to());
    if let Some(date) = message.date() {
        opened.date = local(date.to_timestamp());
    }
    // The text part as written (not one made from the HTML), and the HTML (not one made from the text).
    opened.text = message.text_bodies().find(|p| p.is_text() && !p.is_text_html()).and_then(|p| p.text_contents()).map(str::to_owned);
    opened.html = message.html_bodies().find(|p| p.is_text_html()).and_then(|p| p.text_contents()).map(str::to_owned);
    for part in message.attachments() {
        let ctype = part.content_type();
        let mime = ctype.map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream"))).unwrap_or_else(|| "application/octet-stream".into()).to_ascii_lowercase();
        let cid = part.content_id().map(|c| c.trim_matches(['<', '>']).to_owned());
        let inline = cid.as_ref().is_some_and(|c| opened.html.as_ref().is_some_and(|h| h.contains(&format!("cid:{c}"))));
        let name = part.attachment_name().map(str::to_owned).unwrap_or_else(|| match &cid {
            Some(c) => c.clone(),
            None => format!("{}.{}", "piece", mime.rsplit('/').next().unwrap_or("bin")),
        });
        // A mail joined to this one: kept as a whole file.
        let bytes = match part.message() {
            Some(m) => m.raw_message().to_vec(),
            None => part.contents().to_vec(),
        };
        opened.attachments.push(Attachment { name, mime, cid, bytes, inline });
    }
    opened.blocks = match &opened.html {
        Some(html) => mailhtml::parse(html),
        None => mailhtml::from_text(opened.text.as_deref().unwrap_or_default()),
    };
    opened
}

/// At most `SHOWN_MAX` bytes of `text` (cut on a character).
pub(crate) fn clip(text: &str) -> String {
    if text.len() <= SHOWN_MAX {
        return text.to_owned();
    }
    let mut end = SHOWN_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…", &text[..end])
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// "16:42" today, "14/10" this year, "14/10/2025" before.
pub(crate) fn short_date(ts: i64) -> String {
    let Some(date) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    let now = chrono::Local::now();
    if date.date_naive() == now.date_naive() {
        date.format("%H:%M").to_string()
    } else if date.format("%Y").to_string() == now.format("%Y").to_string() {
        date.format("%d/%m").to_string()
    } else {
        date.format("%d/%m/%Y").to_string()
    }
}

/// The mail as the browser shows it: its HTML (its images inside it), or its text.
pub(crate) fn open_in_browser(opened: &Opened) {
    let Some(dir) = crate::config::config_dir().map(|d| d.join("mail").join("view")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    // Only the last one opened is kept.
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(entry.path());
    }
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let page = match &opened.html {
        Some(html) => {
            let mut html = html.clone();
            for a in &opened.attachments {
                if let Some(cid) = &a.cid {
                    html = html.replace(&format!("cid:{cid}"), &format!("data:{};base64,{}", a.mime, base64(&a.bytes)));
                }
            }
            format!("<!-- {} -->\n<meta charset=\"utf-8\">\n{html}", escape(&opened.subject))
        }
        None => format!("<meta charset=\"utf-8\"><title>{}</title><pre style=\"white-space:pre-wrap;font:14px/1.5 sans-serif\">{}</pre>", escape(&opened.subject), escape(opened.text.as_deref().unwrap_or_default())),
    };
    let path = dir.join(format!("{}.html", opened.id));
    if std::fs::write(&path, page).is_ok() {
        crate::terminal::links::open(&path.to_string_lossy());
    }
}

/// "Name <a@b>" → "Name"; "a@b" stays.
pub(crate) fn name_of(from: &str) -> &str {
    match from.find(" <") {
        Some(at) if at > 0 => from[..at].trim_matches('"'),
        _ => from,
    }
}

/// "Name <a@b>" → "a@b".
pub(crate) fn address_of(from: &str) -> &str {
    match (from.rfind('<'), from.rfind('>')) {
        (Some(a), Some(b)) if b > a => &from[a + 1..b],
        _ => from,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn multipart() {
        let raw = b"From: \"Shop\" <shop@example.com>\r\nTo: bob@example.com\r\nCc: =?utf-8?b?w4lsaXNl?= <elise@example.com>\r\nSubject: =?utf-8?q?Votre_commande_n=C2=B012?=\r\nDate: Fri, 16 Oct 2026 10:00:00 +0200\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"m\"\r\n\r\n--m\r\nContent-Type: multipart/related; boundary=\"r\"\r\n\r\n--r\r\nContent-Type: multipart/alternative; boundary=\"a\"\r\n\r\n--a\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nMerci =C3=A9norm=C3=A9ment\r\n--a\r\nContent-Type: text/html; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<p>Merci =E9norm=E9ment</p><img src=3D\"cid:logo@x\">\r\n--a--\r\n--r\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--r--\r\n--m\r\nContent-Type: application/pdf; name=\"facture.pdf\"\r\nContent-Disposition: attachment; filename=\"facture.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERg==\r\n--m--\r\n";
        let summary = super::Summary { id: "x".into(), subject: "s".into(), to: vec!["bob@example.com".into(), "secret@example.com".into()], ..Default::default() };
        let o = super::read_raw(&summary, raw);
        assert_eq!(o.to, ["bob@example.com"]);
        assert_eq!(o.cc, ["Élise <elise@example.com>"]);
        assert_eq!(o.text.as_deref().map(str::trim), Some("Merci énormément"));
        assert!(o.html.as_deref().unwrap().contains("Merci énormément"));
        let names: Vec<(&str, bool)> = o.attachments.iter().map(|a| (a.name.as_str(), a.inline)).collect();
        assert_eq!(names, [("logo@x", true), ("facture.pdf", false)]);
        assert_eq!(o.attachments[1].bytes, b"%PDF");
        assert!(o.headers.starts_with("From:") && !o.headers.contains("--m"));
    }

    #[test]
    fn base64() {
        assert_eq!(super::base64(b"Ronnie"), "Um9ubmll");
        assert_eq!(super::base64(b"ab"), "YWI=");
        assert_eq!(super::base64(b"a"), "YQ==");
    }
}
