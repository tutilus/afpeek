//! The three views and where their panels go: one view at a time, so that the
//! screen fits a small terminal and opens on the file rather than raw bytes.

use ratatui::{
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::Block,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Summary,
    Tree,
    Records,
    Fields,
    Info,
    Hex,
}

impl Panel {
    pub fn name(self) -> &'static str {
        match self {
            Panel::Summary => "Summary",
            Panel::Tree => "Tree",
            Panel::Records => "Records",
            Panel::Fields => "Fields",
            Panel::Info => "Info",
            Panel::Hex => "Hex",
        }
    }

    /// The Summary only shows text, until step 9.3.
    pub fn focusable(self) -> bool {
        self != Panel::Summary
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Overview,
    Navigate,
    Inspect,
}

impl View {
    /// From the top level down; `1`, `2`, `3` select them.
    pub const ALL: [View; 3] = [View::Overview, View::Navigate, View::Inspect];

    pub fn name(self) -> &'static str {
        match self {
            View::Overview => "overview",
            View::Navigate => "navigate",
            View::Inspect => "inspect",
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
            View::Navigate => Panel::Records,
            View::Inspect => Panel::Fields,
        }
    }

    /// Panels column by column, each from the top: the order of Tab.
    pub fn panels(self) -> &'static [Panel] {
        match self {
            View::Overview => &[Panel::Summary, Panel::Tree],
            View::Navigate => &[Panel::Tree, Panel::Records],
            View::Inspect => &[Panel::Records, Panel::Fields, Panel::Info, Panel::Hex],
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

    /// Next focusable panel of the view, column by column, or the previous one.
    pub fn cycle(self, from: Panel, forward: bool) -> Panel {
        let panels: Vec<Panel> = self
            .panels()
            .iter()
            .copied()
            .filter(|p| p.focusable())
            .collect();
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
                vec![(Panel::Tree, tree), (Panel::Records, records)]
            }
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
                    (Panel::Records, records),
                    (Panel::Fields, fields),
                    (Panel::Info, info),
                    (Panel::Hex, hex),
                ]
            }
        }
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
        assert_eq!(View::Overview.showing(Panel::Records), View::Navigate);
        assert_eq!(View::Navigate.showing(Panel::Fields), View::Inspect);
        assert_eq!(View::Inspect.showing(Panel::Tree), View::Navigate);
        assert_eq!(View::Inspect.showing(Panel::Hex), View::Inspect);
        assert_eq!(View::from_digit('2'), Some(View::Navigate));
        assert_eq!(View::from_digit('0'), None);
        assert_eq!(View::from_digit('4'), None);
        assert_eq!(View::from_name("Inspect"), Some(View::Inspect));
    }

    #[test]
    fn tab_skips_the_summary() {
        let v = View::Inspect;
        assert_eq!(v.cycle(Panel::Records, true), Panel::Fields);
        assert_eq!(v.cycle(Panel::Fields, true), Panel::Info);
        assert_eq!(v.cycle(Panel::Info, true), Panel::Hex);
        assert_eq!(v.cycle(Panel::Hex, true), Panel::Records);
        assert_eq!(v.cycle(Panel::Records, false), Panel::Hex);
        assert_eq!(View::Overview.cycle(Panel::Tree, true), Panel::Tree);
        // A panel the view does not show: back to its home.
        assert_eq!(View::Overview.cycle(Panel::Hex, true), Panel::Tree);
    }
}
