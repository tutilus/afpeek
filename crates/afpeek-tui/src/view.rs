//! The four views and where their panels go: one view at a time, so that the
//! screen fits a small terminal and opens on the file rather than raw bytes.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::{Block, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Summary,
    Tree,
    List,
    Fields,
    Info,
    Hex,
    Raw,
}

impl Panel {
    pub fn name(self) -> &'static str {
        match self {
            Panel::Summary => "Summary",
            Panel::Tree => "Tree",
            Panel::List => "List",
            Panel::Fields => "Fields",
            Panel::Info => "Info",
            Panel::Hex => "Hex",
            Panel::Raw => "Raw",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Overview,
    Navigate,
    Inspect,
    /// The whole file in hex, whatever its structure.
    Raw,
}

impl View {
    /// From the top level down; `1` to `4` select them.
    pub const ALL: [View; 4] = [View::Overview, View::Navigate, View::Inspect, View::Raw];

    pub fn name(self) -> &'static str {
        match self {
            View::Overview => "overview",
            View::Navigate => "navigate",
            View::Inspect => "inspect",
            View::Raw => "raw",
        }
    }

    pub fn from_name(name: &str) -> Option<View> {
        Self::ALL
            .into_iter()
            .find(|v| v.name().eq_ignore_ascii_case(name))
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Overview => "Overview",
            View::Navigate => "Navigate",
            View::Inspect => "Inspect",
            View::Raw => "Raw",
        }
    }

    pub fn number(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(0) + 1
    }

    pub fn from_digit(c: char) -> Option<View> {
        let i = c.to_digit(10)?.checked_sub(1)?;
        Self::ALL.get(i as usize).copied()
    }

    /// The view Esc goes back to.
    pub fn up(self) -> Option<View> {
        Self::ALL.get(self.number().checked_sub(2)?).copied()
    }

    /// Panel focused when the view is entered.
    pub fn home(self) -> Panel {
        match self {
            View::Overview => Panel::Tree,
            View::Navigate => Panel::List,
            View::Inspect => Panel::Fields,
            View::Raw => Panel::Raw,
        }
    }

    /// Panels column by column, each from the top: the order of Tab.
    pub fn panels(self) -> &'static [Panel] {
        match self {
            View::Overview => &[Panel::Summary, Panel::Tree],
            View::Navigate => &[Panel::Tree, Panel::List],
            View::Inspect => &[Panel::List, Panel::Fields, Panel::Info, Panel::Hex],
            View::Raw => &[Panel::Raw],
        }
    }

    pub fn has(self, panel: Panel) -> bool {
        self.panels().contains(&panel)
    }

    /// The nearest view showing `panel`, going down first.
    pub fn showing(self, panel: Panel) -> View {
        let i = self.number() - 1;
        let down = Self::ALL[i..].iter();
        let up = Self::ALL[..i].iter().rev();
        down.chain(up)
            .copied()
            .find(|v| v.has(panel))
            .unwrap_or(self)
    }

    /// Next panel of the view, column by column, or the previous one.
    pub fn cycle(self, from: Panel, forward: bool) -> Panel {
        let panels = self.panels();
        let Some(i) = panels.iter().position(|&p| p == from) else {
            return self.home();
        };
        let step = if forward { 1 } else { panels.len() - 1 };
        panels[(i + step) % panels.len()]
    }

    /// Areas of [`Self::panels`], in the same order.
    pub fn layout(self, area: Rect) -> Vec<(Panel, Rect)> {
        match self {
            View::Overview => {
                let [summary, tree] =
                    Layout::horizontal([Constraint::Percentage(40), Constraint::Min(1)])
                        .areas(area);
                vec![(Panel::Summary, summary), (Panel::Tree, tree)]
            }
            View::Navigate => {
                let [tree, records] =
                    Layout::horizontal([Constraint::Percentage(30), Constraint::Min(1)])
                        .areas(area);
                vec![(Panel::Tree, tree), (Panel::List, records)]
            }
            View::Raw => vec![(Panel::Raw, area)],
            View::Inspect => {
                // The hex view takes the width: its rows hold a multiple of 8 bytes.
                let [left, hex] =
                    Layout::horizontal([Constraint::Percentage(30), Constraint::Min(1)])
                        .areas(area);
                let [records, fields, info] = Layout::vertical([
                    Constraint::Percentage(30),
                    Constraint::Min(3),
                    Constraint::Length(9),
                ])
                .areas(left);
                vec![
                    (Panel::List, records),
                    (Panel::Fields, fields),
                    (Panel::Info, info),
                    (Panel::Hex, hex),
                ]
            }
        }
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

    #[test]
    fn layout_follows_the_panel_order() {
        let area = Rect::new(0, 0, 120, 40);
        for view in View::ALL {
            let layout = view.layout(area);
            let panels: Vec<Panel> = layout.iter().map(|&(p, _)| p).collect();
            assert_eq!(panels, view.panels(), "{view:?}");
            // Column by column: corners sorted by column, then row.
            let corners: Vec<(u16, u16)> = layout.iter().map(|(_, r)| (r.x, r.y)).collect();
            assert!(corners.is_sorted(), "{view:?} {corners:?}");
            assert!(view.has(view.home()));
        }
    }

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

    #[test]
    fn views_go_up_and_down() {
        assert_eq!(View::Inspect.up(), Some(View::Navigate));
        assert_eq!(View::Navigate.up(), Some(View::Overview));
        assert_eq!(View::Overview.up(), None);
        assert_eq!(View::Overview.showing(Panel::List), View::Navigate);
        assert_eq!(View::Navigate.showing(Panel::Fields), View::Inspect);
        assert_eq!(View::Inspect.showing(Panel::Tree), View::Navigate);
        assert_eq!(View::Inspect.showing(Panel::Hex), View::Inspect);
        assert_eq!(View::from_digit('2'), Some(View::Navigate));
        assert_eq!(View::from_digit('0'), None);
        assert_eq!(View::from_digit('4'), Some(View::Raw));
        assert_eq!(View::from_digit('5'), None);
        assert_eq!(View::Raw.up(), Some(View::Inspect));
        assert_eq!(View::from_name("Inspect"), Some(View::Inspect));
    }

    #[test]
    fn tab_goes_round_the_view() {
        let v = View::Inspect;
        assert_eq!(v.cycle(Panel::List, true), Panel::Fields);
        assert_eq!(v.cycle(Panel::Fields, true), Panel::Info);
        assert_eq!(v.cycle(Panel::Info, true), Panel::Hex);
        assert_eq!(v.cycle(Panel::Hex, true), Panel::List);
        assert_eq!(v.cycle(Panel::List, false), Panel::Hex);
        assert_eq!(View::Overview.cycle(Panel::Tree, true), Panel::Summary);
        // A panel the view does not show: back to its home.
        assert_eq!(View::Overview.cycle(Panel::Hex, true), Panel::Tree);
    }
}
