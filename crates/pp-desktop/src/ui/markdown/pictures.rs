//! Images in server Markdown (`![alt](src)`), under the rules of the web app (`imageSource`,
//! `sanitize` in `web/ui.js`): a file is shown through the server, with the server's access
//! checks, and never read from this computer's disk. An image of another site becomes a link,
//! because its address could carry data out when it loads.
//!
//! A picture that is there draws in the text and opens large on a click. While it loads, and when
//! the server does not give it, 1 quiet line has its alt text.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use pp_protocol::types::ConversationId;
use rune::{El, Image, ImageCache, TextStyle, col, text};
use rune_kit::markdown::{ImageFrame, InputEdit, InputTransform};
use rune_kit::{Kit, Markdown, MissingImage, headless};

use super::{has_scheme, percent_decode};
use crate::app_state::{DesktopState, Overlay, reply_image_key};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::kit_focus_ring;

/// The highest an image draws in the text (web `.md img` `max-height`).
const MAX_H: f32 = 460.0;

/// `![alt](dest "title")` in the source.
#[derive(Debug, PartialEq, Eq)]
struct ImageRef<'a> {
    range: Range<usize>,
    alt: &'a str,
    /// As written, without `<…>`.
    dest: &'a str,
    /// The title with its quotes, or empty.
    title: &'a str,
    /// The destination is in `<…>`.
    angled: bool,
    /// The image is the text of a link: `[![alt](src)](href)`.
    in_link: bool,
}

/// What an image's destination names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ImageSource {
    /// A file on the server: absolute, `~/…`, or relative to the session's folder.
    File(String),
    /// An image of another site.
    Web,
    /// Nothing that the app shows.
    Other,
}

/// Port of `imageSource` and `localImage` in `web/ui.js`.
fn image_source(dest: &str) -> ImageSource {
    let dest = dest.trim();
    let lower = dest.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return ImageSource::Web;
    }
    let b = dest.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    let file_url = lower.starts_with("file://");
    if dest.is_empty() || dest.starts_with("//") || (has_scheme(dest) && !drive && !file_url) {
        return ImageSource::Other;
    }
    let path = if file_url {
        let rest = &dest["file://".len()..];
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        // file:///C:/shot.png names C:/shot.png.
        let r = rest.as_bytes();
        if r.len() > 2 && r[0] == b'/' && r[1].is_ascii_alphabetic() && r[2] == b':' {
            &rest[1..]
        } else {
            rest
        }
    } else {
        dest
    };
    let path = percent_decode(path).unwrap_or_else(|| path.to_owned());
    if path.is_empty() || path.contains('\0') {
        return ImageSource::Other;
    }
    ImageSource::File(path)
}

/// Backslash escapes of Markdown resolved: the parser gives the destination like this.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(char::is_ascii_punctuation) {
            continue;
        }
        out.push(c);
    }
    out
}

/// The images written in `src`, not those in code.
fn image_refs(src: &str) -> Vec<ImageRef<'_>> {
    let mut found = Vec::new();
    let b = src.as_bytes();
    let mut fence: Option<(u8, usize)> = None;
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        if line_start {
            line_start = false;
            let line = &src[i..src[i..].find('\n').map_or(src.len(), |e| i + e)];
            let mark = line.trim_start_matches([' ', '\t', '>']);
            let ch = mark.bytes().next().unwrap_or(0);
            let n = mark.bytes().take_while(|&c| c == ch).count();
            let fences = matches!(ch, b'`' | b'~') && n >= 3;
            let skip = match fence {
                Some((open, len)) => {
                    if fences && ch == open && n >= len && mark[n..].trim().is_empty() {
                        fence = None;
                    }
                    true
                }
                None if fences && !(ch == b'`' && mark[n..].contains('`')) => {
                    fence = Some((ch, n));
                    true
                }
                None => false,
            };
            if skip {
                i += line.len() + 1;
                line_start = true;
                continue;
            }
        }
        match b[i] {
            b'\n' => {
                line_start = true;
                i += 1;
            }
            b'\\' => i += 2,
            b'`' => {
                // Inline code ends at as many backticks as it starts with, in the same paragraph.
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let mut at = i + n;
                let mut end = i + n;
                while at < b.len() && !src[at..].starts_with("\n\n") {
                    if b[at] == b'`' {
                        let run = b[at..].iter().take_while(|&&c| c == b'`').count();
                        at += run;
                        if run == n {
                            end = at;
                            break;
                        }
                    } else {
                        at += 1;
                        while !src.is_char_boundary(at) {
                            at += 1;
                        }
                    }
                }
                i = end;
            }
            b'!' if b.get(i + 1) == Some(&b'[') => match image_at(src, i) {
                Some(image) => {
                    i = image.range.end;
                    found.push(image);
                }
                None => i += 2,
            },
            _ => i += 1,
        }
    }
    found
}

/// The image that starts at `at` (`![`).
fn image_at(src: &str, at: usize) -> Option<ImageRef<'_>> {
    let b = src.as_bytes();
    let alt_at = at + 2;
    let mut depth = 0usize;
    let mut i = alt_at;
    loop {
        match *b.get(i)? {
            b'\\' => i += 1,
            b'[' => depth += 1,
            b']' if depth == 0 => break,
            b']' => depth -= 1,
            b'\n' if b.get(i + 1) == Some(&b'\n') => return None,
            _ => {}
        }
        i += 1;
    }
    let alt = &src[alt_at..i];
    if b.get(i + 1) != Some(&b'(') {
        return None;
    }
    let open = i + 2;
    let mut i = open;
    let angled = b.get(i) == Some(&b'<');
    if angled {
        i += src[i..].find(['>', '\n']).filter(|&e| b[i + e] == b'>')?;
    }
    let mut depth = 0usize;
    loop {
        match *b.get(i)? {
            b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 1,
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b'\n' => return None,
            _ => {}
        }
        i += 1;
    }
    let inner = src[open..i].trim();
    let (dest, title) = match inner.as_bytes().last() {
        Some(&q @ (b'"' | b'\'')) if inner.len() > 1 => inner[..inner.len() - 1]
            .rfind(q as char)
            .filter(|&s| s > 0 && inner.as_bytes()[s - 1].is_ascii_whitespace())
            .map_or((inner, ""), |s| (inner[..s].trim_end(), &inner[s..])),
        _ => (inner, ""),
    };
    let dest = if angled { dest.strip_prefix('<')?.strip_suffix('>')? } else { dest };
    (!dest.is_empty()).then(|| ImageRef {
        range: at..i + 1,
        alt,
        dest,
        title,
        angled,
        in_link: at > 0 && b[at - 1] == b'[' && b.get(i + 1) == Some(&b']') && b.get(i + 2) == Some(&b'('),
    })
}

/// The files that the images in `src` name.
pub(crate) fn image_files(src: &str) -> Vec<String> {
    if !src.contains("![") {
        return Vec::new();
    }
    image_refs(src)
        .into_iter()
        .filter_map(|image| match image_source(&unescape(image.dest)) {
            ImageSource::File(path) => Some(path),
            _ => None,
        })
        .collect()
}

/// How `src` is written for the parser: an image of another site is a link, and a name with a
/// space is a destination.
fn edits(src: &str) -> Vec<InputEdit> {
    image_refs(src)
        .into_iter()
        .filter_map(|image| {
            let alt = image.alt.trim();
            let text = match image_source(&unescape(image.dest)) {
                ImageSource::Web if image.in_link => {
                    if alt.is_empty() { "Image".to_owned() } else { alt.to_owned() }
                }
                ImageSource::Web => {
                    let label = if alt.is_empty() { "Image".to_owned() } else { format!("Image: {alt}") };
                    format!("[{label}](<{}>)", image.dest)
                }
                ImageSource::File(_)
                    if !image.angled
                        && image.dest.contains(' ')
                        && !image.dest.contains(['<', '>']) =>
                {
                    let gap = if image.title.is_empty() { "" } else { " " };
                    format!("![{}](<{}>{gap}{})", image.alt, image.dest, image.title)
                }
                _ => return None,
            };
            Some(InputEdit::new(image.range, text))
        })
        .collect()
}

/// What the app has for a file.
#[derive(Clone)]
enum Picture {
    /// The picture, its key in `decoded_images`, and its own size in points.
    Ready(Image, String, [f32; 2]),
    Loading,
    /// Let go to save memory: its key and its own size.
    Away(String, [f32; 2]),
    /// Not asked for here: only the open session loads its files.
    Named,
}

/// The pictures of 1 document. A file that is not here is not available.
#[derive(Clone)]
pub(super) struct Pictures(Rc<HashMap<String, Picture>>);

/// The pictures of `src`, when it has images. Asks the server for the files that are missing.
pub(super) fn pictures(src: &str, s: &DesktopState, conv: Option<ConversationId>) -> Option<Pictures> {
    if !src.contains("![") {
        return None;
    }
    let mut found = HashMap::new();
    for path in image_files(src) {
        let Some(conv) = conv else { continue };
        let key = reply_image_key(conv, &path);
        let image = s.decoded_images.get(&key);
        if let Some(image) = image.filter(|i| i.is_ready() && i.error().is_none()) {
            let [w, h] = s.image_display_size(&key).unwrap_or([1, 1]);
            found.insert(path, Picture::Ready(image.clone(), key, [w as f32, h as f32]));
        } else if let Some([w, h]) = s.reply_image_away(&key).filter(|_| !s.image_fetch_failed.contains(&key)) {
            found.insert(path, Picture::Away(key, [w as f32, h as f32]));
        } else if !s.image_fetch_failed.contains(&key) && image.is_none_or(|i| i.error().is_none()) {
            let comes = image.is_some() || s.request_reply_image(conv, &path);
            found.insert(path, if comes { Picture::Loading } else { Picture::Named });
        }
    }
    Some(Pictures(Rc::new(found)))
}

thread_local! {
    /// Stands for a picture that is not there, so that the frame below draws its line.
    static NOTHING: OnceCell<Image> = const { OnceCell::new() };
}

fn nothing() -> Image {
    NOTHING.with(|cell| {
        cell.get_or_init(|| ImageCache::new(std::sync::Arc::new(|| {})).rgba(1, 1, vec![0; 4]))
            .clone()
    })
}

impl Pictures {
    pub(super) fn add_to(&self, md: Markdown, k: &Kit) -> Markdown {
        let find = {
            let found = self.0.clone();
            move |src: &str| match image_source(src) {
                ImageSource::File(path) => found.get(&path).cloned(),
                _ => None,
            }
        };
        let (images, k) = (find.clone(), k.clone());
        md.missing_image(MissingImage::AltText)
            .input_transform(InputTransform::new(edits))
            .images(move |src| match images(src) {
                Some(Picture::Ready(image, ..)) => Some(image),
                _ => Some(nothing()),
            })
            .image_frame(move |image, frame| match find(frame.src) {
                Some(Picture::Ready(_, key, size)) => draw(image, frame, key, size, &k),
                Some(Picture::Away(key, size)) => away(frame, key, size, &k),
                Some(Picture::Loading) => line("Loading image", frame.alt, &k),
                Some(Picture::Named) => line("Image", frame.alt, &k),
                None => line("Image not available", frame.alt, &k),
            })
    }
}

/// The quiet line in the place of a picture.
fn line(what: &str, alt: &str, k: &Kit) -> El {
    let alt = alt.trim();
    let words = if alt.is_empty() { what.to_owned() } else { format!("{what}: {alt}") };
    text(words)
        .font(TextStyle::new(12.5, 450.0).lh(18.0))
        .color(k.ext::<PocketTokens>().muted)
        .selectable(true)
        .flow()
}

/// The width of a picture in the text: its own, but not higher than [`MAX_H`].
fn width_of([w, h]: [f32; 2]) -> f32 {
    w.min(MAX_H * w / h.max(1.0)).max(24.0)
}

/// Tells the app when a picture or its place is on screen.
fn watched(picture: El, key: String) -> El {
    picture.on_visible(move |st: &mut DesktopState, on, tx| {
        if !st.reply_image_on_screen(&key, on) {
            tx.live_only();
        }
    })
}

/// The place of a picture that was let go: the same size, so that the text does not move.
fn away(frame: &ImageFrame<'_>, key: String, size: [f32; 2], k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let place = col()
        .w_full()
        .max_w(width_of(size))
        .aspect_ratio(size[0] / size[1].max(1.0))
        .clip_rounded(t.r_card)
        .center()
        .radius(t.r_card)
        .border(1.0, t.hair)
        .fill(t.card)
        .child(line("Image", frame.alt, k))
        .hit();
    let press = key.clone();
    let place = headless::Button::new(kit_focus_ring(place, k))
        .label(format!("Show image: {}", frame.alt.trim()))
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, _: &mut rune::Tx| {
            st.bring_back_reply_image(&press);
        })
        .build();
    watched(place, key)
}

/// A picture in the text: at its own size, not wider than the text and not higher than [`MAX_H`].
fn draw(image: El, frame: &ImageFrame<'_>, key: String, size: [f32; 2], k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let alt = frame.alt.trim();
    let name = key.rsplit(['/', '\\', ':']).next().unwrap_or_default();
    let title = if alt.is_empty() { name } else { alt }.to_owned();
    let image = image
        .max_w(width_of(size))
        .radius(t.r_card)
        .border(1.0, t.hair)
        .fill(t.card)
        .hit();
    let press = key.clone();
    let image = headless::Button::new(kit_focus_ring(image, k))
        .label(format!("Open image: {title}"))
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, _: &mut rune::Tx| {
            st.lightbox_image_key = Some(press.clone());
            st.lightbox_title = title.clone();
            st.open_overlay(Overlay::ImageLightbox);
        })
        .build();
    watched(image, key)
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
