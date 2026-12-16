//! The three views and where their panels go: one view at a time, so that the
//! screen fits a small terminal and opens on the file rather than raw bytes.

use ratatui::layout::{Constraint, Layout, Rect};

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

    /// Summary and Info only show text.
    pub fn focusable(self) -> bool {
        !matches!(self, Panel::Summary | Panel::Info)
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

    /// Panels in Z order: by their top-left corner, row by row.
    pub fn panels(self) -> &'static [Panel] {
        match self {
            View::Overview => &[Panel::Summary, Panel::Tree],
            View::Navigate => &[Panel::Tree, Panel::Records],
            View::Inspect => &[Panel::Records, Panel::Hex, Panel::Fields, Panel::Info],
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

    /// Next focusable panel of the view in Z order, or the previous one.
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
                    (Panel::Hex, hex),
                    (Panel::Fields, fields),
                    (Panel::Info, info),
                ]
            }
        }
    }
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
            // Z order: corners sorted by row, then column.
            let corners: Vec<(u16, u16)> = layout.iter().map(|(_, r)| (r.y, r.x)).collect();
            assert!(corners.is_sorted(), "{view:?} {corners:?}");
            assert!(view.has(view.home()));
        }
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
    fn tab_skips_text_panels() {
        let v = View::Inspect;
        assert_eq!(v.cycle(Panel::Records, true), Panel::Hex);
        assert_eq!(v.cycle(Panel::Hex, true), Panel::Fields);
        assert_eq!(v.cycle(Panel::Fields, true), Panel::Records);
        assert_eq!(v.cycle(Panel::Records, false), Panel::Fields);
        assert_eq!(View::Overview.cycle(Panel::Tree, true), Panel::Tree);
        // A panel the view does not show: back to its home.
        assert_eq!(View::Overview.cycle(Panel::Hex, true), Panel::Tree);
    }
}
