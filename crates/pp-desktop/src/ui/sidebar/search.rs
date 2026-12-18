
use rune::{Cursor, El, TextStyle, Tx, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;


pub(super) fn render_search_and_filters(s: &DesktopState, t: &PocketTokens, k: &Kit) -> (El, Option<El>) {
    // Search row: TextInput + Tag Filter icon button + platform Command Palette shortcut
    let mut search_input = TextInput::new(&s.sidebar_search_edit)
        .placeholder("Search titles or folders")
        .leading_icon(k.glyph.search)
        .width(None)
        .height(30.0)
        .on_edit(|st: &mut DesktopState| &mut st.sidebar_search_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.sidebar_search = st.sidebar_search_edit.text.clone();
        });

    if !s.sidebar_search_edit.text.is_empty() {
        search_input = search_input
            .clear_button()
            .on_action(|st: &mut DesktopState, _tx: &mut Tx| {
                st.sidebar_search_edit.clear();
                st.app.sidebar_search.clear();
            });
    }

    let tag_filter_count = s.app.tag_filter.len();
    let mut tag_filter_btn = row()
        .key("sidebar-tag-filter-btn")
        .h(30.0)
        .px(7.0)
        .gap(4.0)
        .center()
        .radius(t.r_control)
        .fill(if tag_filter_count > 0 {
            t.brand_soft
        } else {
            t.card
        })
        .border(
            1.0,
            if tag_filter_count > 0 {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .hover_fill(if tag_filter_count > 0 {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .cursor(Cursor::Pointer)
        .hit()
        .help("Filter sessions by tags")
        .on_press(|st: &mut DesktopState| {
            if st.app.session_tags.is_empty() {
                st.send_command(BackendCommand::LoadSessionTags);
            }
            st.open_overlay(Overlay::FilterTags);
        })
        .child(icons::svg(
            &icons::TAG,
            13.5,
            if tag_filter_count > 0 {
                t.brand
            } else {
                t.muted
            },
        ));

    if tag_filter_count > 0 {
        tag_filter_btn = tag_filter_btn.child(
            el().px(4.0)
                .py(0.5)
                .radius(t.r_pill)
                .fill(t.brand_fill)
                .child(
                    text(tag_filter_count.to_string())
                        .font(TextStyle::new(9.5, 650.0).mono().lh(11.0))
                        .color(t.brand_fill_ink),
                ),
        );
    }

    let cmd_chord = icons::mod_chord("K");
    let search_row = row()
        .key("sidebar-search-row")
        .w_full()
        .px(12.0)
        .pb(if s.app.tag_filter.is_empty() { 8.0 } else { 5.0 })
        .gap(5.0)
        .items_center()
        .child(
            row()
                .key("sidebar-search-wrap")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(search_input.build(k).key("sidebar-search-input")),
        )
        .child(tag_filter_btn)
        .child(
            el().key("sidebar-launcher-btn")
                .h(30.0)
                .px(7.0)
                .center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help(format!("Open Command Palette ({cmd_chord})"))
                .on_press(|st: &mut DesktopState| {
                    st.open_launcher("");
                })
                .child(
                    text(cmd_chord)
                        .font(TextStyle::new(10.5, 540.0).mono().lh(14.0))
                        .color(t.muted),
                ),
        );

    // Removable active tag filter pills (AND filter)
    let active_tag_pills = if !s.app.tag_filter.is_empty() {
        let mut pills = row()
            .key("sidebar-active-tag-filters")
            .w_full()
            .px(12.0)
            .pb(7.0)
            .gap(5.0)
            .flex_wrap()
            .items_center();

        for (idx, tag) in s.app.tag_filter.iter().enumerate() {
            let tag_rm = tag.clone();
            pills = pills.child(
                row()
                    .key(format!("sb-tag-flt-{idx}-{tag}"))
                    .px(7.0)
                    .py(2.0)
                    .gap(4.0)
                    .items_center()
                    .radius(t.r_pill)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.45))
                    .hover_fill(t.brand.alpha(0.22))
                    .fluid()
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.app
                            .tag_filter
                            .retain(|x| !x.eq_ignore_ascii_case(&tag_rm));
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    })
                    .child(text(format!("#{tag}")).font(k.ty.small_medium).color(t.brand).truncate())
                    .child(icons::svg(&icons::CLOSE, 10.0, t.brand)),
            );
        }

        if s.app.tag_filter.len() > 1 {
            pills = pills.child(
                el().key("sb-tag-flt-clear")
                    .px(5.0)
                    .py(2.0)
                    .radius(t.r_row)
                    .hover_fill(t.card)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(|st: &mut DesktopState| {
                        st.app.tag_filter.clear();
                        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                        st.save_prefs();
                    })
                    .child(text("Clear").font(k.ty.small).color(t.muted)),
            );
        }
        Some(pills)
    } else {
        None
    };

    (search_row, active_tag_pills)
}
