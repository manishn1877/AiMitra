//! SSRF-safe web access for agents. Blocks private networks, cloud-metadata addresses,
//! credentials in URLs and non-http schemes; validates every redirect hop; pins the connection
//! to the address that was validated (defeats DNS rebinding); caps size and time.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use futures::StreamExt;
use serde::Serialize;
use url::{Host, Url};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, Default)]
pub struct FetchPolicy {
    /// Loopback (127.0.0.0/8, ::1, localhost) is blocked unless this is set (tests only).
    pub allow_loopback: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedPage {
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub text: String,
    pub truncated: bool,
}

fn v4_blocked(ip: Ipv4Addr, p: FetchPolicy) -> bool {
    let o = ip.octets();
    if ip.is_loopback() {
        return !p.allow_loopback;
    }
    ip.is_private()
        || ip.is_link_local() // 169.254.0.0/16 incl. cloud metadata
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT
        || o[0] == 0
        || o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
}

pub fn ip_blocked(ip: IpAddr, p: FetchPolicy) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_blocked(v4, p),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4_blocked(v4, p);
            }
            if v6.is_loopback() {
                return !p.allow_loopback;
            }
            let s = v6.segments();
            v6.is_unspecified() || v6.is_multicast() || (s[0] & 0xfe00) == 0xfc00 /* ULA */ || (s[0] & 0xffc0) == 0xfe80 /* link-local */
                || v6 == Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0, 0)
        }
    }
}

fn host_blocked(host: &str, p: FetchPolicy) -> bool {
    let h = host.trim_end_matches('.').to_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return !p.allow_loopback;
    }
    h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".lan")
        || h.ends_with(".home.arpa")
        || h == "metadata.google.internal"
}

/// Syntactic checks (no DNS): scheme, credentials, literal IPs, private-looking host names.
pub fn check_url(raw: &str, p: FetchPolicy) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| Error::Invalid("not a valid URL".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Invalid("only http(s) URLs are allowed".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Invalid(
            "URLs with embedded credentials are not allowed".into(),
        ));
    }
    match url.host() {
        None => return Err(Error::Invalid("URL has no host".into())),
        Some(Host::Ipv4(ip)) if ip_blocked(IpAddr::V4(ip), p) => return Err(blocked()),
        Some(Host::Ipv6(ip)) if ip_blocked(IpAddr::V6(ip), p) => return Err(blocked()),
        Some(Host::Domain(d)) if host_blocked(d, p) => return Err(blocked()),
        _ => {}
    }
    Ok(url)
}

fn blocked() -> Error {
    Error::Invalid("that address is on a private or local network and is blocked for safety".into())
}

/// Resolves the host and returns the first address after checking that *all* are allowed.
async fn resolve_checked(url: &Url, p: FetchPolicy) -> Result<Option<SocketAddr>> {
    let Some(Host::Domain(d)) = url.host() else {
        return Ok(None);
    };
    let port = url.port_or_known_default().unwrap_or(80);
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((d.to_string(), port))
        .await
        .map_err(|_| Error::Network("could not resolve host".into()))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| ip_blocked(a.ip(), p)) {
        return Err(blocked());
    }
    Ok(Some(addrs[0]))
}

/// Plain text from HTML: drops script/style/comments, strips tags, decodes common entities.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_lowercase();
    let b = html.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let rest = &lower[i..];
            let skip_to = if rest.starts_with("<script") {
                rest.find("</script>").map(|e| e + 9)
            } else if rest.starts_with("<style") {
                rest.find("</style>").map(|e| e + 8)
            } else if rest.starts_with("<!--") {
                rest.find("-->").map(|e| e + 3)
            } else {
                None
            };
            if let Some(n) = skip_to {
                i += n;
                continue;
            }
            let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            let tag = rest[1..end.min(rest.len())].trim_start_matches('/');
            if [
                "p", "br", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section",
                "article",
            ]
            .iter()
            .any(|t| tag.starts_with(t))
            {
                out.push('\n');
            }
            i += end;
        } else {
            let ch = html[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut cleaned = String::new();
    let mut blank = 0;
    for line in out.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            if blank == 1 && !cleaned.is_empty() {
                cleaned.push('\n');
            }
        } else {
            blank = 0;
            cleaned.push_str(&l);
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

/// Fetches a text page safely. Follows at most 5 redirects, re-validating each hop.
pub async fn safe_fetch(
    raw_url: &str,
    policy: FetchPolicy,
    max_bytes: usize,
    timeout: Duration,
) -> Result<FetchedPage> {
    let mut url = check_url(raw_url, policy)?;
    for _hop in 0..=5 {
        let pinned = resolve_checked(&url, policy).await?;
        let mut cb = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .user_agent(concat!("AiMitra/", env!("CARGO_PKG_VERSION")));
        if let (Some(addr), Some(host)) = (pinned, url.host_str()) {
            cb = cb.resolve(host, addr);
        }
        let resp = cb
            .build()
            .map_err(Error::from)?
            .get(url.as_str())
            .header(
                "Accept",
                "text/html,text/plain,application/json;q=0.9,*/*;q=0.1",
            )
            .send()
            .await?;
        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| Error::Network("redirect without location".into()))?;
            url = check_url(
                url.join(loc)
                    .map_err(|_| Error::Network("bad redirect".into()))?
                    .as_str(),
                policy,
            )?;
            continue;
        }
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let ct = content_type.to_lowercase();
        if !(ct.is_empty()
            || ct.starts_with("text/")
            || ct.contains("json")
            || ct.contains("xml")
            || ct.contains("javascript"))
        {
            return Err(Error::Invalid(format!(
                "unsupported content type '{content_type}' (only text pages are read)"
            )));
        }
        let mut body: Vec<u8> = Vec::new();
        let mut truncated = false;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            body.extend_from_slice(&chunk.map_err(Error::from)?);
            if body.len() > max_bytes {
                body.truncate(max_bytes);
                truncated = true;
                break;
            }
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        let text = if ct.contains("html") {
            html_to_text(&text)
        } else {
            text
        };
        return Ok(FetchedPage {
            url: url.to_string(),
            status: status.as_u16(),
            content_type,
            text,
            truncated,
        });
    }
    Err(Error::Network("too many redirects".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::header, response::IntoResponse, routing::get, Router};

    const STRICT: FetchPolicy = FetchPolicy {
        allow_loopback: false,
    };
    const LOOP: FetchPolicy = FetchPolicy {
        allow_loopback: true,
    };

    #[test]
    fn blocks_private_and_metadata_addresses() {
        for u in [
            "http://127.0.0.1/",
            "http://localhost:8080/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://0.0.0.0/",
            "http://100.64.0.1/",
            "http://printer.local/",
            "http://metadata.google.internal/",
            "http://api.internal/",
            "http://foo.localhost/",
            "http://2130706433/", // decimal form of 127.0.0.1 (the url crate normalises it)
        ] {
            assert!(check_url(u, STRICT).is_err(), "{u} must be blocked");
        }
        for u in [
            "https://example.com/",
            "http://93.184.216.34/",
            "https://sub.example.org:8443/x?y=1",
        ] {
            assert!(check_url(u, STRICT).is_ok(), "{u} must be allowed");
        }
        assert!(check_url("http://127.0.0.1/", LOOP).is_ok());
        assert!(
            check_url("http://169.254.169.254/", LOOP).is_err(),
            "metadata stays blocked even with loopback allowed"
        );
    }

    #[test]
    fn rejects_bad_schemes_and_credentials() {
        for u in [
            "file:///etc/passwd",
            "ftp://example.com/",
            "gopher://x/",
            "javascript:alert(1)",
            "http://user:pw@example.com/",
            "http://",
            "not a url",
        ] {
            assert!(check_url(u, STRICT).is_err(), "{u}");
        }
    }

    #[test]
    fn html_to_text_strips_markup_and_scripts() {
        let t = html_to_text("<html><head><style>p{}</style><script>alert('x')</script></head><body><h1>Title</h1><p>Hello &amp; <b>welcome</b></p><!-- c --><p>Bye</p></body></html>");
        assert_eq!(t, "Title\n\nHello & welcome\n\nBye");
        assert!(!t.contains("alert") && !t.contains('<'));
    }

    async fn serve() -> String {
        let app = Router::new()
            .route(
                "/page",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html")],
                        "<p>Hello <b>web</b></p>",
                    )
                }),
            )
            .route(
                "/big",
                get(|| async { ([(header::CONTENT_TYPE, "text/plain")], "x".repeat(10_000)) }),
            )
            .route(
                "/bin",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "application/octet-stream")],
                        vec![0u8; 10],
                    )
                }),
            )
            .route(
                "/meta",
                get(|| async {
                    (
                        [(header::LOCATION, "http://169.254.169.254/latest/meta-data/")],
                        axum::http::StatusCode::FOUND,
                    )
                        .into_response()
                }),
            )
            .route(
                "/loop",
                get(|| async {
                    ([(header::LOCATION, "/loop")], axum::http::StatusCode::FOUND).into_response()
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn fetch_is_blocked_by_default_and_works_when_loopback_allowed() {
        let base = serve().await;
        let t = Duration::from_secs(5);
        assert!(safe_fetch(&format!("{base}/page"), STRICT, 1000, t)
            .await
            .is_err());
        let p = safe_fetch(&format!("{base}/page"), LOOP, 1000, t)
            .await
            .unwrap();
        assert_eq!((p.status, p.text.as_str()), (200, "Hello web"));
        let big = safe_fetch(&format!("{base}/big"), LOOP, 500, t)
            .await
            .unwrap();
        assert!(big.truncated && big.text.len() == 500);
        assert!(safe_fetch(&format!("{base}/bin"), LOOP, 500, t)
            .await
            .unwrap_err()
            .to_string()
            .contains("unsupported content type"));
    }

    #[tokio::test]
    async fn redirects_are_revalidated() {
        let base = serve().await;
        let t = Duration::from_secs(5);
        let e = safe_fetch(&format!("{base}/meta"), LOOP, 500, t)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("blocked"), "{e}");
        assert!(safe_fetch(&format!("{base}/loop"), LOOP, 500, t)
            .await
            .unwrap_err()
            .to_string()
            .contains("too many redirects"));
    }
}
