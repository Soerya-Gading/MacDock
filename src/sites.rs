//! Reading what is typed into Spotlight as a web address, or as a website to add to or take out of the user's
//! own list (SearchSites): "add gmail mail.google.com", "github.com/rust-lang", "remove gmail".

/// Endings that are far more often a file or a library's name than a site; with a path or https:// they still count.
const FILES: [&str; 32] = [
    "exe", "msi", "txt", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "png", "jpg", "jpeg", "gif", "svg", "webp", "mp3",
    "mp4", "mkv", "zip", "rar", "json", "xml", "html", "js", "ts", "css", "md", "lnk", "bat", "log",
];

/// The full address for a word that is one ("github.com", "localhost:3000", "https://a.b/c"), else None.
pub fn address(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\') {
        return None;
    }
    let low = s.to_lowercase();
    let (scheme, rest) = if low.starts_with("https://") {
        (true, &s[8..])
    } else if low.starts_with("http://") {
        (true, &s[7..])
    } else {
        (false, s)
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    if port.is_some_and(|p| p.is_empty() || p.parse::<u16>().is_err()) {
        return None;
    }
    let labels: Vec<&str> = name.split('.').collect();
    if labels.iter().any(|l| l.is_empty() || !l.chars().all(|c| c.is_alphanumeric() || c == '-')) {
        return None; // also "name@mail.com"
    }
    let local = name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::Ipv4Addr>().is_ok();
    if scheme {
        return Some(s.to_string());
    }
    if local {
        return (port.is_some() || !tail.is_empty()).then(|| format!("http://{s}"));
    }
    let last = labels.last()?.to_lowercase();
    let site = labels.len() >= 2 && last.chars().count() >= 2 && last.chars().all(char::is_alphabetic);
    let file = tail.is_empty() && port.is_none() && labels.len() == 2 && FILES.contains(&last.as_str());
    (site && !file).then(|| format!("https://{s}"))
}

/// An address as it is shown: without the scheme, www. and a lone slash at the end.
pub fn short(url: &str) -> &str {
    let s = url.split_once("://").map_or(url, |(_, r)| r);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.strip_suffix('/').unwrap_or(s)
}

/// A name for a site that was given none: "https://www.github.com/x" is Github.
fn name_of(url: &str) -> String {
    let host = short(url).split(['/', '?', '#', ':']).next().unwrap_or_default();
    let mut l: Vec<&str> = host.split('.').collect();
    if l.len() > 1 && host.parse::<std::net::Ipv4Addr>().is_err() {
        l.pop();
        if l.len() > 1 && ["co", "com", "ac", "go", "or", "net", "org", "web"].contains(l.last().unwrap()) {
            l.pop(); // tokopedia.co.id
        }
        return capital(l.last().unwrap());
    }
    capital(host)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn after<'a>(q: &'a str, words: &[&str]) -> Option<&'a str> {
    let (first, rest) = q.trim().split_once(char::is_whitespace).unwrap_or((q.trim(), ""));
    words.iter().any(|w| first.eq_ignore_ascii_case(w)).then_some(rest.trim())
}

/// What follows "add" / "remove" when the search starts with it.
pub fn add_words(q: &str) -> Option<&str> {
    after(q, &["add", "tambah", "tambahkan"])
}
pub fn remove_words(q: &str) -> Option<&str> {
    after(q, &["remove", "delete", "hapus"]).filter(|r| !r.is_empty())
}

/// (name, address) from "gmail mail.google.com", either way round, or from an address alone when `bare`.
pub fn entry(s: &str, bare: bool) -> Option<(String, String)> {
    let words: Vec<&str> = s.split_whitespace().collect();
    if let [one] = words[..] {
        let url = address(one).filter(|_| bare)?;
        return Some((name_of(&url), url));
    }
    let (last, first) = (words.last()?, words.first()?);
    let (url, name) = match (address(last), address(first)) {
        (Some(u), _) => (u, words[..words.len() - 1].join(" ")),
        (None, Some(u)) => (u, words[1..].join(" ")),
        _ => return None,
    };
    // Spotlight looks for websites from two letters on
    (2..=40).contains(&name.chars().count()).then(|| (capital(&name), url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_told_from_other_words() {
        for (s, want) in [
            ("github.com", "https://github.com"), ("GitHub.com/Rust-Lang?q=A", "https://GitHub.com/Rust-Lang?q=A"),
            ("http://a.b/c", "http://a.b/c"), ("HTTPS://x.com", "HTTPS://x.com"), ("localhost:3000", "http://localhost:3000"),
            ("192.168.1.1/admin", "http://192.168.1.1/admin"), ("docs.rs", "https://docs.rs"), ("a.com/x.pdf", "https://a.com/x.pdf"),
        ] {
            assert_eq!(address(s).as_deref(), Some(want));
        }
        for s in ["", "github", "report.pdf", "node.js", "3.14", "1.2.3", "me@mail.com", "a..com", "https://", "file://x.com", "javascript:alert(1)", "a.com:x", "a.com/\"b", "a.com\\b", ".com", "localhost"] {
            assert_eq!(address(s), None, "{s}");
        }
    }

    #[test]
    fn entries_have_a_name_and_an_address() {
        let e = |s: &str, bare| entry(s, bare).map(|(n, u)| format!("{n}|{u}"));
        assert_eq!(e("gmail mail.google.com", false).as_deref(), Some("Gmail|https://mail.google.com"));
        assert_eq!(e("https://a.com/x My Page", false).as_deref(), Some("My Page|https://a.com/x"));
        assert_eq!(e("www.github.com", true).as_deref(), Some("Github|https://www.github.com"));
        assert_eq!(e("tokopedia.co.id", true).as_deref(), Some("Tokopedia|https://tokopedia.co.id"));
        assert_eq!(e("localhost:3000", true).as_deref(), Some("Localhost|http://localhost:3000"));
        assert_eq!(e("github.com", false), None);
        assert_eq!(e("just some words", true), None);
        assert_eq!(e("x a.com", true), None);
        assert_eq!(e("", true), None);
        assert_eq!(add_words("Add gmail a.com"), Some("gmail a.com"));
        assert_eq!((add_words("add"), add_words("address"), remove_words("remove"), remove_words("hapus gmail")), (Some(""), None, None, Some("gmail")));
        assert_eq!(short("https://www.youtube.com/"), "youtube.com");
    }
}
