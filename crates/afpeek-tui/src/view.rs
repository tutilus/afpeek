//! What the screen shows and where: a center (summary, records or raw bytes), the
//! tree beside it, and a bottom panel of tabs, the last two shown on demand.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::{Block, Paragraph},
};

/// What takes the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Tree,
    Summary,
    List,
    Raw,
    Fields,
    Hex,
    Matches,
    Anomalies,
    Changes,
}

impl Panel {
    pub fn name(self) -> &'static str {
        match self {
            Panel::Tree => "Tree",
            Panel::Summary => "Summary",
            Panel::List => "Records",
            Panel::Raw => "Raw",
            Panel::Fields => "Fields",
            Panel::Hex => "Hex",
            Panel::Matches => "Matches",
            Panel::Anomalies => "Anomalies",
            Panel::Changes => "Changes",
        }
    }
}

/// The center: the file as a whole, as records, as bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Summary,
    Records,
    /// The whole file in hex, whatever its structure.
    Raw,
}

impl View {
    /// `1` to `3` select them.
    pub const ALL: [View; 3] = [View::Summary, View::Records, View::Raw];

    pub fn title(self) -> &'static str {
        match self {
            View::Summary => "Summary",
            View::Records => "Records",
            View::Raw => "Raw",
        }
    }

    /// From a setting; the views of version 1.0 go to the nearest one.
    pub fn from_name(name: &str) -> Option<View> {
        match name.to_ascii_lowercase().as_str() {
            "summary" | "overview" => Some(View::Summary),
            "records" | "navigate" | "inspect" => Some(View::Records),
            "raw" => Some(View::Raw),
            _ => None,
        }
    }

    pub fn number(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(0) + 1
    }

    pub fn from_digit(c: char) -> Option<View> {
        let i = c.to_digit(10)?.checked_sub(1)?;
        Self::ALL.get(i as usize).copied()
    }

    pub fn panel(self) -> Panel {
        match self {
            View::Summary => Panel::Summary,
            View::Records => Panel::List,
            View::Raw => Panel::Raw,
        }
    }
}

/// Tabs of the bottom panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    /// The selected record: fields and hex.
    #[default]
    Details,
    Matches,
    Anomalies,
    Changes,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Details, Tab::Matches, Tab::Anomalies, Tab::Changes];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Details => "Details",
            Tab::Matches => "Matches",
            Tab::Anomalies => "Anomalies",
            Tab::Changes => "Changes",
        }
    }

    /// The next tab, or the previous one, wrapping.
    pub fn next(self, forward: bool) -> Tab {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        let step = if forward { 1 } else { Self::ALL.len() - 1 };
        Self::ALL[(i + step) % Self::ALL.len()]
    }

    /// Its panels, from the left; the first takes the focus.
    pub fn panels(self) -> &'static [Panel] {
        match self {
            Tab::Details => &[Panel::Fields, Panel::Hex],
            Tab::Matches => &[Panel::Matches],
            Tab::Anomalies => &[Panel::Anomalies],
            Tab::Changes => &[Panel::Changes],
        }
    }

    /// The tab holding `panel`.
    fn of(panel: Panel) -> Option<Tab> {
        Self::ALL.into_iter().find(|t| t.panels().contains(&panel))
    }
}

/// Width below which the tree only shows while it has the focus.
const NARROW: u16 = 70;
/// Height below which the bottom panel does too, taking all of it.
const LOW: u16 = 14;

/// Width of the hex for rows of 16 bytes, borders included, and the least left to
/// the fields for that.
const HEX_16: u16 = 79;
const MIN_FIELDS: u16 = 34;

/// What is shown, kept as it was chosen even when the screen is too small for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub view: View,
    pub tree: bool,
    pub bottom: bool,
    pub tab: Tab,
}

/// Areas of the panels shown, and of the line of tabs above the bottom panel.
pub struct Areas {
    pub panels: Vec<(Panel, Rect)>,
    pub tabs: Option<Rect>,
}

impl Screen {
    /// The summary is about no record: it has no details.
    fn shows_bottom(&self) -> bool {
        self.bottom && !(self.view == View::Summary && self.tab == Tab::Details)
    }

    /// Panels shown, in the order of Tab.
    pub fn panels(&self) -> Vec<Panel> {
        let tree = self.tree.then_some(Panel::Tree);
        let bottom = self.shows_bottom().then(|| self.tab.panels());
        let center = std::iter::once(self.view.panel());
        let bottom = bottom.into_iter().flatten().copied();
        tree.into_iter().chain(center).chain(bottom).collect()
    }

    pub fn has(&self, panel: Panel) -> bool {
        self.panels().contains(&panel)
    }

    /// Shows `panel`, hiding as little as possible.
    pub fn reveal(&mut self, panel: Panel) {
        match panel {
            Panel::Tree => self.tree = true,
            Panel::Summary => self.view = View::Summary,
            Panel::List => self.view = View::Records,
            Panel::Raw => self.view = View::Raw,
            _ => {
                self.bottom = true;
                self.tab = Tab::of(panel).unwrap_or(self.tab);
                if self.view == View::Summary && self.tab == Tab::Details {
                    self.view = View::Records;
                }
            }
        }
    }

    /// The next panel shown, or the previous one.
    pub fn cycle(&self, from: Panel, forward: bool) -> Panel {
        let panels = self.panels();
        let Some(i) = panels.iter().position(|&p| p == from) else {
            return self.view.panel();
        };
        let step = if forward { 1 } else { panels.len() - 1 };
        panels[(i + step) % panels.len()]
    }

    pub fn layout(&self, area: Rect, focus: Panel) -> Areas {
        let below = Tab::of(focus).is_some();
        let low = area.height < LOW;
        let bottom = self.shows_bottom() && (!low || below);
        let (above, bottom) = match (bottom, low) {
            (false, _) => (Some(area), None),
            (true, true) => (None, Some(area)),
            (true, false) => {
                let [above, bottom] =
                    Layout::vertical([Constraint::Min(1), Constraint::Percentage(48)]).areas(area);
                (Some(above), Some(bottom))
            }
        };
        let mut panels = Vec::new();
        if let Some(above) = above {
            let tree = self.tree && (area.width >= NARROW || focus == Panel::Tree);
            let width = if tree {
                (above.width * 3 / 10).clamp(24, 44)
            } else {
                0
            };
            let [left, center] =
                Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(above);
            if tree {
                panels.push((Panel::Tree, left));
            }
            panels.push((self.view.panel(), center));
        }
        let tabs = bottom.map(|bottom| {
            let [tabs, body] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(bottom);
            match self.tab.panels() {
                &[left, right] => {
                    // The hex takes the width: for 16 bytes a row as soon as it can.
                    let third = body.width * 36 / 100;
                    let width = match body.width.saturating_sub(HEX_16) {
                        rest if rest >= MIN_FIELDS => third.min(rest),
                        _ => third,
                    };
                    let halves = [Constraint::Length(width), Constraint::Min(1)];
                    let [a, b] = Layout::horizontal(halves).areas(body);
                    panels.extend([(left, a), (right, b)]);
                }
                one => panels.extend(one.iter().map(|&p| (p, body))),
            }
            tabs
        });
        Areas { panels, tabs }
    }
}

/// Vertical scroll of a text panel (Summary, Info), clamped when drawn.
#[derive(Debug, Default, Clone, Copy)]
pub struct TextScroll {
    /// First line shown, counted after wrapping.
    top: u16,
    /// Lines shown at the last draw.
    height: u16,
}

impl TextScroll {
    pub fn key(&mut self, code: KeyCode) {
        let page = self.height.saturating_sub(1).max(1);
        let top = self.top;
        self.top = match code {
            KeyCode::Down | KeyCode::Char('j') => top.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => top.saturating_sub(1),
            KeyCode::PageDown => top.saturating_add(page),
            KeyCode::PageUp => top.saturating_sub(page),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => u16::MAX,
            _ => return,
        };
    }

    /// Draws `text` from the first line shown, no further than its last screenful,
    /// with [`scroll_indicator`].
    pub fn render(&mut self, frame: &mut Frame, area: Rect, block: Block, text: Paragraph) {
        let inner = block.inner(area);
        let total = u16::try_from(text.line_count(inner.width)).unwrap_or(u16::MAX);
        self.height = inner.height;
        self.top = self.top.min(total.saturating_sub(inner.height));
        let block = scroll_indicator(block, self.top.into(), inner.height.into(), total.into());
        frame.render_widget(text.scroll((self.top, 0)).block(block), area);
    }
}

/// Shows in the bottom border which lines of `total` a scrolled panel shows,
/// from `top`: `▲▼ 2–8/14`, arrows where lines are hidden; nothing when all fit.
pub fn scroll_indicator(block: Block<'_>, top: usize, shown: usize, total: usize) -> Block<'_> {
    if total <= shown {
        return block;
    }
    let last = (top + shown).min(total);
    let text = format!("{}–{last}/{total}", top + 1);
    with_arrows(block, top > 0, last < total, &text)
}

/// Arrows only, for a panel that cannot count its lines cheaply (the folded tree).
pub fn scroll_arrows(block: Block<'_>, up: bool, down: bool) -> Block<'_> {
    with_arrows(block, up, down, "")
}

fn with_arrows<'a>(block: Block<'a>, up: bool, down: bool, text: &str) -> Block<'a> {
    if !up && !down {
        return block;
    }
    let up = if up { "▲" } else { " " };
    let down = if down { "▼" } else { " " };
    let text = format!(" {up}{down} {text}");
    block.title_bottom(Line::from(text.trim_end().to_owned() + " ").right_aligned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bottom(block: Block) -> String {
        let area = Rect::new(0, 0, 30, 3);
        let mut buffer = ratatui::buffer::Buffer::empty(area);
        ratatui::widgets::Widget::render(block, area, &mut buffer);
        (0..30).map(|x| buffer[(x, 2)].symbol()).collect()
    }

    #[test]
    fn scroll_indicator_shows_hidden_lines() {
        let b = || Block::bordered();
        assert_eq!(bottom(scroll_indicator(b(), 0, 7, 7)), bottom(b()));
        assert!(bottom(scroll_indicator(b(), 0, 7, 14)).ends_with(" ▼ 1–7/14 ┘"));
        assert!(bottom(scroll_indicator(b(), 1, 7, 14)).ends_with(" ▲▼ 2–8/14 ┘"));
        assert!(bottom(scroll_indicator(b(), 7, 7, 14)).ends_with(" ▲  8–14/14 ┘"));
        assert!(bottom(scroll_arrows(b(), true, false)).ends_with(" ▲ ┘"));
        assert_eq!(bottom(scroll_arrows(b(), false, false)), bottom(b()));
    }

    const ALL: Screen = Screen {
        view: View::Records,
        tree: true,
        bottom: true,
        tab: Tab::Details,
    };

    #[test]
    fn names_of_views() {
        for view in View::ALL {
            assert_eq!(View::from_name(view.title()), Some(view));
            let digit = char::from_digit(view.number() as u32, 10).unwrap();
            assert_eq!(View::from_digit(digit), Some(view));
        }
        // Settings of version 1.0.
        assert_eq!(View::from_name("Inspect"), Some(View::Records));
        assert_eq!(View::from_name("overview"), Some(View::Summary));
        assert_eq!(View::from_name("other"), None);
        assert_eq!((View::from_digit('0'), View::from_digit('4')), (None, None));
    }

    #[test]
    fn tab_goes_round_what_is_shown() {
        let order = [Panel::Tree, Panel::List, Panel::Fields, Panel::Hex];
        assert_eq!(ALL.panels(), order);
        for (i, &p) in order.iter().enumerate() {
            let next = order[(i + 1) % order.len()];
            assert_eq!(ALL.cycle(p, true), next);
            assert_eq!(ALL.cycle(next, false), p);
        }
        // One not shown: to the center.
        assert_eq!(ALL.cycle(Panel::Matches, true), Panel::List);
        let summary = Screen {
            view: View::Summary,
            ..ALL
        };
        assert_eq!(summary.panels(), [Panel::Tree, Panel::Summary]);
    }

    #[test]
    fn panels_are_revealed() {
        let mut s = Screen {
            view: View::Summary,
            tree: false,
            bottom: false,
            tab: Tab::Details,
        };
        s.reveal(Panel::Anomalies);
        assert_eq!(s.panels(), [Panel::Summary, Panel::Anomalies]);
        s.reveal(Panel::Hex);
        assert_eq!(s.panels(), [Panel::List, Panel::Fields, Panel::Hex]);
        s.reveal(Panel::Raw);
        s.reveal(Panel::Tree);
        assert_eq!(
            s.panels(),
            [Panel::Tree, Panel::Raw, Panel::Fields, Panel::Hex]
        );
    }

    #[test]
    fn small_screens_keep_the_center_then_the_focus() {
        let shown = |width, height, focus| -> Vec<Panel> {
            let areas = ALL.layout(Rect::new(0, 0, width, height), focus);
            assert!(
                areas
                    .panels
                    .iter()
                    .all(|(_, r)| r.width > 0 && r.height > 0)
            );
            areas.panels.iter().map(|&(p, _)| p).collect()
        };
        assert_eq!(shown(80, 21, Panel::List), ALL.panels());
        assert_eq!(
            shown(60, 21, Panel::List),
            [Panel::List, Panel::Fields, Panel::Hex]
        );
        assert_eq!(shown(60, 21, Panel::Tree), ALL.panels());
        assert_eq!(shown(80, 10, Panel::List), [Panel::Tree, Panel::List]);
        assert_eq!(shown(80, 10, Panel::Hex), [Panel::Fields, Panel::Hex]);
    }
}
