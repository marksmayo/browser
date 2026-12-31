//! Web app manifests (https://w3c.github.io/manifest/): what a site says of itself for when it is
//! kept as an app: what it is called, its pictures, where it starts and how far it reaches.

use crate::css::Color;
use serde_json::Value;
use url::Url;

/// How much of a browser is around an app.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Display {
    Fullscreen,
    Standalone,
    MinimalUi,
    #[default]
    Browser,
}

impl Display {
    pub fn parse(t: &str) -> Option<Display> {
        Some(match t.trim().to_ascii_lowercase().as_str() {
            "fullscreen" => Display::Fullscreen,
            "standalone" => Display::Standalone,
            "minimal-ui" => Display::MinimalUi,
            "browser" => Display::Browser,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Display::Fullscreen => "fullscreen",
            Display::Standalone => "standalone",
            Display::MinimalUi => "minimal-ui",
            Display::Browser => "browser",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Icon {
    pub src: Url,
    pub kind: String,
    /// How large it is; (0, 0) is any size.
    pub sizes: Vec<(u32, u32)>,
    /// Good as it is; made to be cut to a shape; made to be drawn in one colour.
    pub any: bool,
    pub maskable: bool,
    pub monochrome: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Shortcut {
    pub name: String,
    pub url: Url,
    pub icons: Vec<Icon>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Manifest {
    pub name: String,
    pub short_name: String,
    pub description: String,
    /// What tells it from other apps, whatever else about it changes.
    pub id: Url,
    pub start: Url,
    pub scope: Url,
    /// The first way of being shown that it asks for and there is.
    pub display: Display,
    pub orientation: String,
    pub theme: Option<Color>,
    pub background: Option<Color>,
    pub icons: Vec<Icon>,
    pub shortcuts: Vec<Shortcut>,
}

/// A colour as it is written in CSS.
pub fn color(text: &str) -> Option<Color> {
    let toks: Vec<crate::css::Tok> = crate::css::tokenize(text).into_iter().filter(|t| !matches!(t, crate::css::Tok::Ws)).collect();
    match toks.as_slice() {
        [t] => crate::css::parse_color(t).flatten(),
        _ => None,
    }
}

fn text(v: &Value) -> String {
    v.as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

fn icons(v: &Value, base: &Url) -> Vec<Icon> {
    v.as_array().into_iter().flatten().filter_map(|i| {
        let src = base.join(i["src"].as_str()?).ok().filter(|u| matches!(u.scheme(), "http" | "https" | "data"))?;
        let sizes = i["sizes"].as_str().unwrap_or("").split_ascii_whitespace().filter_map(|s| {
            let s = s.to_ascii_lowercase();
            if s == "any" {
                return Some((0, 0));
            }
            let (w, h) = s.split_once('x')?;
            let n = |t: &str| t.parse::<u32>().ok().filter(|n| *n > 0 && !t.starts_with('0'));
            Some((n(w)?, n(h)?))
        }).collect();
        let purposes: Vec<String> = i["purpose"].as_str().unwrap_or("any").split_ascii_whitespace().map(str::to_ascii_lowercase).collect();
        let has = |p: &str| purposes.iter().any(|x| x == p);
        let icon = Icon { src, kind: i["type"].as_str().unwrap_or("").to_ascii_lowercase(), sizes, any: has("any") || purposes.is_empty(), maskable: has("maskable"), monochrome: has("monochrome") };
        // One for purposes nobody knows is no use.
        (icon.any || icon.maskable || icon.monochrome).then_some(icon)
    }).collect()
}

/// Is an address within a scope?
pub fn within(url: &Url, scope: &Url) -> bool {
    url.origin() == scope.origin() && url.path().starts_with(scope.path())
}

impl Manifest {
    /// Read a manifest that came from `at` for the page at `page`. What is wrong in it is left out.
    pub fn parse(source: &str, at: &Url, page: &Url) -> Option<Manifest> {
        let v: Value = serde_json::from_str(source.trim_start_matches('\u{feff}')).ok()?;
        v.as_object()?;
        let bare = |mut u: Url| {
            u.set_fragment(None);
            u
        };
        let start = v["start_url"].as_str().filter(|s| !s.is_empty()).and_then(|s| at.join(s).ok()).filter(|u| u.origin() == page.origin()).unwrap_or_else(|| bare(page.clone()));
        // The identity: an address of the start's origin, or the start itself.
        let id = v["id"].as_str().filter(|s| !s.is_empty()).and_then(|s| Url::parse(&start.origin().ascii_serialization()).ok()?.join(s).ok()).filter(|u| u.origin() == start.origin()).unwrap_or_else(|| start.clone());
        let around = start.join(".").unwrap_or_else(|_| start.clone());
        let plain = |mut u: Url| {
            u.set_query(None);
            u.set_fragment(None);
            u
        };
        let scope = v["scope"].as_str().filter(|s| !s.is_empty()).and_then(|s| at.join(s).ok()).map(plain).filter(|s| within(&start, s)).unwrap_or(plain(around));
        let first = v["display_override"].as_array().into_iter().flatten().filter_map(|d| d.as_str()).find_map(Display::parse);
        Some(Manifest {
            name: text(&v["name"]),
            short_name: text(&v["short_name"]),
            description: text(&v["description"]),
            id: bare(id),
            display: first.or_else(|| v["display"].as_str().and_then(Display::parse)).unwrap_or_default(),
            orientation: v["orientation"].as_str().map(str::to_ascii_lowercase).filter(|o| ["any", "natural", "landscape", "landscape-primary", "landscape-secondary", "portrait", "portrait-primary", "portrait-secondary"].contains(&o.as_str())).unwrap_or_default(),
            theme: v["theme_color"].as_str().and_then(color),
            background: v["background_color"].as_str().and_then(color),
            icons: icons(&v["icons"], at),
            shortcuts: v["shortcuts"].as_array().into_iter().flatten().filter_map(|s| {
                let url = at.join(s["url"].as_str()?).ok().filter(|u| within(u, &scope))?;
                Some(Shortcut { name: Some(text(&s["name"])).filter(|n| !n.is_empty())?, url, icons: icons(&s["icons"], at) })
            }).collect(),
            start,
            scope,
        })
    }

    /// What to call it where there is room.
    pub fn title(&self) -> &str {
        if self.name.is_empty() { &self.short_name } else { &self.name }
    }

    /// The picture to show it by at a size: the smallest that is large enough, or else the largest.
    pub fn icon(&self, size: u32) -> Option<&Icon> {
        let of = |i: &&Icon| i.sizes.iter().map(|s| if s.0 == 0 { u32::MAX } else { s.0.min(s.1) }).max().unwrap_or(0);
        let known = |i: &&Icon| i.kind.is_empty() || ["image/png", "image/svg+xml", "image/webp", "image/jpeg", "image/gif"].contains(&i.kind.as_str());
        for good in [|i: &&Icon| i.any, |i: &&Icon| i.maskable] {
            let these = || self.icons.iter().filter(good).filter(known);
            if let Some(i) = these().filter(|i| of(i) >= size).min_by_key(of).or_else(|| these().max_by_key(of)) {
                return Some(i);
            }
        }
        None
    }

    /// Why this cannot be kept as an app, if it cannot: what Chromium asks of a site.
    pub fn lacks(&self) -> Option<&'static str> {
        let large = |i: &Icon| i.any && i.sizes.iter().any(|s| s.0 == 0 || s.0.min(s.1) >= 144);
        if !crate::service::secure(&self.start) {
            Some("it did not come over a secure connection")
        } else if self.title().is_empty() {
            Some("it does not say what it is called")
        } else if self.display == Display::Browser {
            Some("it wants to be shown in a browser")
        } else if !self.icons.iter().any(large) {
            Some("it has no icon of 144 pixels or more")
        } else {
            None
        }
    }
}

/// The colour a page's `<meta name=theme-color>` asks for, as things are now.
pub fn theme(dom: &crate::dom::Dom) -> Option<Color> {
    dom.descendants(crate::dom::Dom::ROOT).into_iter().filter_map(|n| dom.element(n)).find_map(|e| {
        let named = e.tag == "meta" && e.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("theme-color")) && crate::css::media_attr_matches(e.attr("media").unwrap_or(""));
        named.then(|| e.attr("content").and_then(color)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Manifest {
        Manifest::parse(json, &Url::parse("https://a.example/app/site.webmanifest").unwrap(), &Url::parse("https://a.example/app/page?x#y").unwrap()).unwrap()
    }

    #[test]
    fn a_manifest_is_read_as_the_specification_says() {
        let m = read(r##"{"name":"  A  long name ","short_name":"Short","description":"d","start_url":"start?a=1","display":"minimal-ui","display_override":["window-controls-overlay","STANDALONE"],"orientation":"Portrait","theme_color":"#123456","background_color":"rgb(1,2,3)",
            "icons":[{"src":"i.png","sizes":"48x48 96X96 0x3 x","type":"image/png"},{"src":"m.png","sizes":"512x512","purpose":"maskable"},{"src":"n.png","sizes":"512x512","purpose":"something"},{"src":"v.svg","sizes":"any","purpose":"any monochrome"},{"sizes":"1x1"}],
            "shortcuts":[{"name":"New","url":"new"},{"name":"","url":"x"},{"name":"Far","url":"https://b.example/"}]}"##);
        assert_eq!((m.name.as_str(), m.short_name.as_str(), m.start.as_str(), m.scope.as_str(), m.id.as_str()), ("A long name", "Short", "https://a.example/app/start?a=1", "https://a.example/app/", "https://a.example/app/start?a=1"));
        assert_eq!((m.display, m.orientation.as_str(), m.theme, m.background), (Display::Standalone, "portrait", Some(Color { r: 0x12, g: 0x34, b: 0x56, a: 255 }), Some(Color { r: 1, g: 2, b: 3, a: 255 })));
        assert_eq!(m.icons.iter().map(|i| (i.src.path(), i.sizes.clone(), i.any, i.maskable, i.monochrome)).collect::<Vec<_>>(), [("/app/i.png", vec![(48, 48), (96, 96)], true, false, false), ("/app/m.png", vec![(512, 512)], false, true, false), ("/app/v.svg", vec![(0, 0)], true, false, true)]);
        assert_eq!((m.icon(64).unwrap().src.path(), m.icon(192).unwrap().src.path()), ("/app/i.png", "/app/v.svg"));
        assert_eq!(m.shortcuts.iter().map(|s| (s.name.as_str(), s.url.path())).collect::<Vec<_>>(), [("New", "/app/new")]);
        assert_eq!(m.lacks(), None);
        // What is of the wrong kind, or of another origin, is as if it were not there.
        let m = read(r#"{"name":5,"start_url":"https://b.example/","scope":"/other/","display":"tabbed","theme_color":"no colour","icons":{}}"#);
        assert_eq!((m.title(), m.start.as_str(), m.scope.as_str(), m.display, m.theme), ("", "https://a.example/app/page?x", "https://a.example/app/", Display::Browser, None));
        assert!(m.lacks().is_some() && m.icon(1).is_none());
        let m = read(r#"{"id":"/one?x#y","scope":"/?q#f","start_url":"/s"}"#);
        assert_eq!((m.id.as_str(), m.scope.as_str()), ("https://a.example/one?x", "https://a.example/"));
        assert!(Manifest::parse("[]", &m.id, &m.id).is_none() && Manifest::parse("{", &m.id, &m.id).is_none());
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(within(&u("https://a.example/x/y"), &u("https://a.example/x")) && !within(&u("https://a.example/y"), &u("https://a.example/x")) && !within(&u("http://a.example/x"), &u("https://a.example/x")));
    }

    #[test]
    fn a_page_names_its_colour() {
        let of = |h: &str| theme(&crate::html::parse(h));
        assert_eq!(of("<meta name=theme-color content='red' media='(max-width: 1px)'><meta name=Theme-Color content='#010203'>"), Some(Color { r: 1, g: 2, b: 3, a: 255 }));
        assert_eq!((of("<meta name=theme-color content=nonsense>"), of("<p>")), (None, None));
    }
}
