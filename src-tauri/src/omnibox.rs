use crate::models::{
    Bookmark, BrowserSettings, HistoryEntry, OmniboxSuggestion, SearchEngine, TabInfo,
};
use std::sync::OnceLock;
use url::Url;

pub const INTERNAL_PAGES: &[(&str, &str)] = &[
    ("luma://newtab", "New Tab"),
    ("luma://settings", "Settings"),
    ("luma://settings/defaultBrowser", "Settings — Default browser"),
    ("luma://history", "History"),
    ("luma://bookmarks", "Bookmarks"),
    ("luma://downloads", "Downloads"),
    ("luma://extensions", "Extensions & Userscripts"),
    ("luma://passwords", "Passwords & Logins"),
    ("luma://blocked", "Security Warning — Luma Safe Browsing"),
    ("luma://flow", "Luma Flow — Cross-Device Sync"),
];

pub fn is_internal_url(url: &str) -> bool {
    url.starts_with("luma://")
}

// Keep links from older profiles usable without changing external URLs.
pub fn upgrade_internal_url(url: &mut String) -> bool {
    if let Some(rest) = url.strip_prefix("velo://") {
        *url = format!("luma://{rest}");
        return true;
    }
    false
}

pub fn internal_page_title(url: &str) -> String {
    let base = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    for (u, title) in INTERNAL_PAGES {
        if u.eq_ignore_ascii_case(base) {
            return (*title).to_string();
        }
    }
    if base.to_ascii_lowercase().starts_with("luma://settings/") {
        return "Settings".into();
    }
    "Luma".into()
}

pub fn resolve_input(raw: &str, settings: &BrowserSettings) -> String {
    let input = raw.trim();
    if input.is_empty() {
        return "luma://newtab".into();
    }

    if let Some(rest) = input.strip_prefix("chrome://") {
        let slug = rest.split('?').next().unwrap_or(rest).trim_end_matches('/');
        let slug_lower = slug.to_ascii_lowercase();
        if let Some(sub) = slug_lower.strip_prefix("settings/") {
            let safe_sub: String = sub
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
                .take(64)
                .collect();
            if safe_sub == "defaultbrowser" || safe_sub == "default" {
                return "luma://settings/defaultBrowser".into();
            }
            if !safe_sub.is_empty() {
                return format!("luma://settings/{}", safe_sub);
            }
            return "luma://settings".into();
        }
        let normalized = match slug_lower.as_str() {
            "settings" | "history" | "bookmarks" | "downloads" | "extensions" | "newtab" | "passwords" | "flow" => {
                format!("luma://{}", slug_lower)
            }
            _ => "luma://newtab".into(),
        };
        return normalized;
    }
    if input.starts_with("luma://") || input.starts_with("velo://") {
        let mut url = input.to_string();
        upgrade_internal_url(&mut url);
        return url;
    }

    if let Some((_, url, _)) = match_bang(input, settings) {
        return url;
    }

    if input.eq_ignore_ascii_case("about:blank") {
        return "about:blank".into();
    }
    if input.starts_with("chrome-extension://") {
        return input.to_string();
    }
    if input.starts_with("https://") || input.starts_with("http://") {
        return crate::shield::ShieldEngine::maybe_upgrade_https(input, settings.https_only);
    }

    if !input.contains(' ') && looks_like_host(input) {
        let scheme = if is_local_input(input) {
            "http"
        } else {
            "https"
        };
        let candidate = format!("{}://{}", scheme, input);
        if Url::parse(&candidate).is_ok() {
            return candidate;
        }
    }

    let engine = settings
        .search_engines
        .iter()
        .find(|e| e.id == settings.default_search_engine)
        .or_else(|| settings.search_engines.first());

    match engine {
        Some(e) => format_search_url(&e.url_template, input),
        None => format_search_url(
            &format!("https://{}{}", "www.google.com", "/search?q={query}"),
            input,
        ),
    }
}

fn builtin_bang_fallback(kw_lower: &str) -> Option<(&'static str, String, String)> {
    let mk = |host: &str, path: &str| format!("https://{}{}", host, path);
    match kw_lower {
        "!g" => Some(("Google", mk("www.google.com", "/"), mk("www.google.com", "/search?q={query}"))),
        "!yt" => Some(("YouTube", mk("www.youtube.com", "/"), mk("www.youtube.com", "/results?search_query={query}"))),
        "!gh" => Some(("GitHub", mk("github.com", "/"), mk("github.com", "/search?q={query}"))),
        "!w" => Some(("Wikipedia", mk("en.wikipedia.org", "/"), mk("en.wikipedia.org", "/wiki/Special:Search?search={query}"))),
        "!ddg" => Some(("DuckDuckGo", mk("duckduckgo.com", "/"), mk("duckduckgo.com", "/?q={query}"))),
        "!b" => Some(("Bing", mk("www.bing.com", "/"), mk("www.bing.com", "/search?q={query}"))),
        "!br" => Some(("Brave Search", mk("search.brave.com", "/"), mk("search.brave.com", "/search?q={query}"))),
        "!r" => Some(("Reddit", mk("www.reddit.com", "/"), mk("www.reddit.com", "/search/?q={query}"))),
        "!gm" | "!gemini" => Some(("Gemini", mk("gemini.google.com", "/app"), mk("gemini.google.com", "/app"))),
        _ => None,
    }
}

fn origin_home_from_template(template: &str) -> String {
    if let Ok(parsed) = Url::parse(&template.replace("{query}", "test")) {
        if let Some(host) = parsed.host_str() {
            return format!("{}://{}/", parsed.scheme(), host);
        }
    }
    template.to_string()
}

/// Matches bang commands both with a query (`!yt lofi`) and standalone (`!yt` -> YouTube homepage).
/// Returns `(engine_name, target_url, query_part)`.
pub fn match_bang(input: &str, settings: &BrowserSettings) -> Option<(String, String, String)> {
    let trimmed = input.trim();
    if !trimmed.starts_with('!') {
        return None;
    }
    let (kw, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((k, r)) => (k, r.trim()),
        None => (trimmed, ""),
    };
    if let Some(engine) = settings
        .search_engines
        .iter()
        .find(|e| e.keyword.eq_ignore_ascii_case(kw))
    {
        let target = if rest.is_empty() {
            origin_home_from_template(&engine.url_template)
        } else {
            format_search_url(&engine.url_template, rest)
        };
        return Some((engine.name.clone(), target, rest.to_string()));
    }
    let kw_l = kw.to_ascii_lowercase();
    if let Some((name, home, tpl)) = builtin_bang_fallback(&kw_l) {
        let target = if rest.is_empty() {
            home
        } else {
            format_search_url(&tpl, rest)
        };
        return Some((name.to_string(), target, rest.to_string()));
    }
    None
}

fn format_search_url(template: &str, query: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    template.replace("{query}", &encoded)
}

pub fn looks_like_host(input: &str) -> bool {
    let host_part = input.split('/').next().unwrap_or(input);
    let host_only = host_part.split(':').next().unwrap_or(host_part);

    if host_only.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if host_only.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    if let Some((_, tld)) = host_only.rsplit_once('.') {
        let valid_chars = host_only
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        return valid_chars
            && !host_only.starts_with('.')
            && !host_only.ends_with('.')
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic());
    }
    false
}

fn is_local_input(input: &str) -> bool {
    let host_part = input.split('/').next().unwrap_or(input);
    let host_only = host_part.split(':').next().unwrap_or(host_part);
    crate::shield::is_local_or_lan_host(host_only)
}

pub fn build_local_suggestions(
    query: &str,
    tabs: &[TabInfo],
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    settings: &BrowserSettings,
) -> Vec<OmniboxSuggestion> {
    let q = query.trim().to_ascii_lowercase();
    let mut results = Vec::new();

    if q.is_empty() {
        for h in history.iter().take(6) {
            results.push(OmniboxSuggestion {
                kind: "history".into(),
                title: if h.title.is_empty() {
                    h.url.clone()
                } else {
                    h.title.clone()
                },
                url: h.url.clone(),
                subtitle: h.url.clone(),
                tab_id: None,
            });
        }
        return results;
    }

    let resolved = resolve_input(query, settings);
    if let Some((eng_name, bang_url, bang_q)) = match_bang(query, settings) {
        let title = if bang_q.is_empty() {
            format!("Open {}", eng_name)
        } else {
            format!("Search {} for \"{}\"", eng_name, bang_q)
        };
        results.push(OmniboxSuggestion {
            kind: "bang".into(),
            title,
            url: bang_url.clone(),
            subtitle: if bang_q.is_empty() {
                bang_url
            } else {
                format!("Shortcut • {}", eng_name)
            },
            tab_id: None,
        });
    } else if looks_like_host(query.trim())
        || query.trim().starts_with("http://")
        || query.trim().starts_with("https://")
        || query.trim().starts_with("luma://")
    {
        results.push(OmniboxSuggestion {
            kind: "url".into(),
            title: resolved.clone(),
            url: resolved,
            subtitle: "Visit site".into(),
            tab_id: None,
        });
    } else {
        results.push(OmniboxSuggestion {
            kind: "search".into(),
            title: query.trim().to_string(),
            url: resolved,
            subtitle: format!("{} Search", active_engine_name(settings)),
            tab_id: None,
        });
    }

    for tab in tabs {
        if tab.title.to_ascii_lowercase().contains(&q) || tab.url.to_ascii_lowercase().contains(&q)
        {
            results.push(OmniboxSuggestion {
                kind: "tab".into(),
                title: tab.title.clone(),
                url: tab.url.clone(),
                subtitle: "Switch to open tab".into(),
                tab_id: Some(tab.id.clone()),
            });
            if results.len() >= 4 {
                break;
            }
        }
    }

    for (url, title) in INTERNAL_PAGES {
        if url.contains(&q) || title.to_ascii_lowercase().contains(&q) {
            if !results.iter().any(|r| r.url == *url) {
                results.push(OmniboxSuggestion {
                    kind: "internal".into(),
                    title: (*title).to_string(),
                    url: (*url).to_string(),
                    subtitle: (*url).to_string(),
                    tab_id: None,
                });
            }
        }
    }

    for b in bookmarks {
        if b.title.to_ascii_lowercase().contains(&q) || b.url.to_ascii_lowercase().contains(&q) {
            if !results.iter().any(|r| r.url == b.url) {
                results.push(OmniboxSuggestion {
                    kind: "bookmark".into(),
                    title: b.title.clone(),
                    url: b.url.clone(),
                    subtitle: format!("Bookmark - {}", b.folder),
                    tab_id: None,
                });
            }
        }
        if results.len() >= 8 {
            break;
        }
    }

    for h in history {
        if h.title.to_ascii_lowercase().contains(&q) || h.url.to_ascii_lowercase().contains(&q) {
            if !results.iter().any(|r| r.url == h.url) {
                results.push(OmniboxSuggestion {
                    kind: "history".into(),
                    title: if h.title.is_empty() {
                        h.url.clone()
                    } else {
                        h.title.clone()
                    },
                    url: h.url.clone(),
                    subtitle: h.url.clone(),
                    tab_id: None,
                });
            }
        }
        if results.len() >= 10 {
            break;
        }
    }

    results
}

fn active_engine_name(settings: &BrowserSettings) -> &str {
    settings
        .search_engines
        .iter()
        .find(|e| e.id == settings.default_search_engine)
        .map(|e| e.name.as_str())
        .unwrap_or("Google")
}

fn suggest_http_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_millis(1800))
                .pool_idle_timeout(std::time::Duration::from_secs(60))
                .user_agent(
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
                )
                .build()
                .ok()
        })
        .as_ref()
}

pub fn parse_suggest_response(
    json: &serde_json::Value,
    query: &str,
    engine: &SearchEngine,
) -> Vec<OmniboxSuggestion> {
    let q = query.trim();
    let Some(arr) = json.get(1).and_then(|v| v.as_array()) else {
        return vec![];
    };
    let descriptions = json.get(2).and_then(|v| v.as_array());
    let suggest_types = json
        .get(4)
        .and_then(|v| v.get("google:suggesttype"))
        .and_then(|v| v.as_array());

    let mut out = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        if out.len() >= 8 {
            break;
        }
        let Some(raw_term) = item.as_str() else {
            continue;
        };
        let term = raw_term.trim();
        if term.is_empty() || term.eq_ignore_ascii_case(q) {
            continue;
        }
        if out
            .iter()
            .any(|existing: &OmniboxSuggestion| existing.title.eq_ignore_ascii_case(term))
        {
            continue;
        }

        let kind_hint = suggest_types
            .and_then(|types| types.get(idx))
            .and_then(|v| v.as_str())
            .unwrap_or("QUERY");
        let desc = descriptions
            .and_then(|descs| descs.get(idx))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");

        if kind_hint.eq_ignore_ascii_case("NAVIGATION")
            || term.starts_with("http://")
            || term.starts_with("https://")
        {
            let target_url = if term.starts_with("http://") || term.starts_with("https://") {
                term.to_string()
            } else {
                format!("https://{}", term)
            };
            out.push(OmniboxSuggestion {
                kind: "url".into(),
                title: if !desc.is_empty() {
                    desc.to_string()
                } else {
                    term.to_string()
                },
                url: target_url.clone(),
                subtitle: target_url,
                tab_id: None,
            });
        } else {
            out.push(OmniboxSuggestion {
                kind: "search".into(),
                title: term.to_string(),
                url: format_search_url(&engine.url_template, term),
                subtitle: if !desc.is_empty() && !desc.eq_ignore_ascii_case(term) {
                    format!("{} — {}", desc, engine.name)
                } else {
                    format!("{} Search", engine.name)
                },
                tab_id: None,
            });
        }
    }
    out
}

pub fn merge_omnibox_suggestions(
    local: Vec<OmniboxSuggestion>,
    remote: Vec<OmniboxSuggestion>,
) -> Vec<OmniboxSuggestion> {
    if local.is_empty() {
        return remote.into_iter().take(10).collect();
    }
    if remote.is_empty() {
        return local.into_iter().take(10).collect();
    }

    let mut merged: Vec<OmniboxSuggestion> = Vec::with_capacity(10);
    let mut local_iter = local.into_iter();
    let Some(primary) = local_iter.next() else {
        return remote.into_iter().take(10).collect();
    };
    let primary_is_search = primary.kind == "search";
    merged.push(primary);

    let rest_local: Vec<OmniboxSuggestion> = local_iter.collect();
    if !primary_is_search {
        for item in rest_local {
            if merged.len() >= 10 {
                break;
            }
            if !merged
                .iter()
                .any(|m| m.url == item.url || m.title.eq_ignore_ascii_case(&item.title))
            {
                merged.push(item);
            }
        }
        for r in remote {
            if merged.len() >= 10 {
                break;
            }
            if !merged
                .iter()
                .any(|m| m.url == r.url || m.title.eq_ignore_ascii_case(&r.title))
            {
                merged.push(r);
            }
        }
        return merged;
    }

    // For search queries, match Chrome/Opera GX behavior:
    // 1. Primary "Search ..." row
    // 2. At most 1 matching open tab ("Switch to tab")
    // 3. Live Google/engine predictions in exact remote order (never suppressed by history)
    // 4. Complementary local bookmarks, internal pages, and history filling up to 10 rows
    let mut deferred_local = Vec::new();
    let mut tabs_added = 0usize;
    for item in rest_local {
        if item.kind == "tab" && tabs_added < 1 {
            merged.push(item);
            tabs_added += 1;
        } else {
            deferred_local.push(item);
        }
    }

    let remote_cap = if deferred_local.is_empty() { 8 } else { 7 };
    let mut remote_added = 0usize;
    for r in remote {
        if merged.len() >= 10 || remote_added >= remote_cap {
            break;
        }
        if !merged
            .iter()
            .any(|m| m.url == r.url || m.title.eq_ignore_ascii_case(&r.title))
        {
            merged.push(r);
            remote_added += 1;
        }
    }

    for item in deferred_local {
        if merged.len() >= 10 {
            break;
        }
        if !merged
            .iter()
            .any(|m| m.url == item.url || m.title.eq_ignore_ascii_case(&item.title))
        {
            merged.push(item);
        }
    }

    merged
}

pub async fn fetch_remote_suggestions(
    query: &str,
    settings: &BrowserSettings,
) -> Vec<OmniboxSuggestion> {
    let q = query.trim();
    if !settings.omnibox_suggestions
        || q.is_empty()
        || looks_like_host(q)
        || q.starts_with("http://")
        || q.starts_with("https://")
        || q.starts_with("luma://")
        || match_bang(q, settings).is_some()
    {
        return vec![];
    }

    let engine = settings
        .search_engines
        .iter()
        .find(|e| e.id == settings.default_search_engine);
    let Some(engine) = engine else {
        return vec![];
    };
    let fallback_suggest: Option<String> = engine
        .suggest_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            BrowserSettings::default()
                .search_engines
                .into_iter()
                .find(|e| e.id == engine.id)
                .and_then(|e| e.suggest_url)
        });
    let Some(suggest_tmpl) = fallback_suggest else {
        return vec![];
    };

    let url = format_search_url(&suggest_tmpl, q);
    let Some(client) = suggest_http_client() else {
        return vec![];
    };

    let Ok(resp) = client.get(&url).send().await else {
        return vec![];
    };
    if !resp.status().is_success() {
        return vec![];
    }
    let Ok(json) = resp.json::<serde_json::Value>().await else {
        return vec![];
    };

    parse_suggest_response(&json, q, engine)
}

pub fn export_bookmarks_html(bookmarks: &[Bookmark]) -> String {
    let mut by_folder: std::collections::BTreeMap<&str, Vec<&Bookmark>> =
        std::collections::BTreeMap::new();
    for b in bookmarks {
        by_folder.entry(b.folder.as_str()).or_default().push(b);
    }

    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- Exported by Luma Browser -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n\
         <H1>Bookmarks</H1>\n\
         <DL><p>\n",
    );

    for (folder, items) in by_folder {
        out.push_str(&format!(
            "  <DT><H3>{}</H3>\n  <DL><p>\n",
            escape_html(folder)
        ));
        for item in items {
            out.push_str(&format!(
                "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
                escape_html(&item.url),
                item.created_at,
                escape_html(&item.title)
            ));
        }
        out.push_str("  </DL><p>\n");
    }
    out.push_str("</DL><p>\n");
    out
}

pub fn parse_bookmarks_html(html: &str) -> Vec<(String, String, String)> {
    let mut results = Vec::new();
    let mut folder_stack: Vec<String> = vec!["Bookmarks Bar".into()];

    for raw_line in html.lines() {
        let line = raw_line.trim();
        let upper = line.to_ascii_uppercase();

        if upper.contains("</DL>") && folder_stack.len() > 1 {
            folder_stack.pop();
            continue;
        }

        if let Some(h3_start) = upper.find("<H3") {
            if let Some(gt) = line[h3_start..].find('>') {
                let rest = &line[h3_start + gt + 1..];
                if let Some(end) = rest.to_ascii_uppercase().find("</H3>") {
                    let folder_name = unescape_html(rest[..end].trim());
                    if !folder_name.is_empty() {
                        folder_stack.push(folder_name);
                    }
                }
            }
            continue;
        }

        if let Some(a_start) = upper.find("<A ") {
            let tag_slice = &line[a_start..];
            let href = extract_attr(tag_slice, "HREF");
            if let (Some(url), Some(gt)) = (href, tag_slice.find('>')) {
                let after_gt = &tag_slice[gt + 1..];
                let title = if let Some(end) = after_gt.to_ascii_uppercase().find("</A>") {
                    unescape_html(after_gt[..end].trim())
                } else {
                    url.clone()
                };
                if url.starts_with("http://")
                    || url.starts_with("https://")
                    || url.starts_with("luma://")
                {
                    let folder = folder_stack
                        .last()
                        .cloned()
                        .unwrap_or_else(|| "Bookmarks Bar".into());
                    results.push((
                        if title.is_empty() { url.clone() } else { title },
                        unescape_html(&url),
                        folder,
                    ));
                }
            }
        }
    }

    results
}

fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    let upper = tag.to_ascii_uppercase();
    let needle = format!("{}=", attr_name);
    let pos = upper.find(&needle)?;
    let rest = &tag[pos + needle.len()..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(stripped[..end].to_string())
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        let end = stripped.find('\'')?;
        Some(stripped[..end].to_string())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unescape_html(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

pub fn favicon_url_for(raw_url: &str) -> Option<String> {
    if is_internal_url(raw_url) || raw_url.starts_with("chrome-extension://") {
        return None;
    }
    let parsed = Url::parse(raw_url).ok()?;
    let host = parsed.host_str()?;
    if crate::shield::is_local_or_lan_host(host) {
        return Some(format!("{}://{}/favicon.ico", parsed.scheme(), host));
    }
    let full = format!("{}://{}", "https", host);
    let enc_url: String = url::form_urlencoded::byte_serialize(full.as_bytes()).collect();
    Some(format!(
        "{}://{}/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url={}&size=128",
        "https", "t2.gstatic.com", enc_url
    ))
}
