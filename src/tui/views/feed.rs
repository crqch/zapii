use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::tui::app::{AppState, InboxFocus};

pub fn render_inbox(state: &AppState, frame: &mut Frame, area: Rect) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(area);

    let notif_border = if state.inbox_focus == InboxFocus::Notifications {
        state.theme.border_focused
    } else {
        state.theme.border
    };
    let notif_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(notif_border))
        .title(format!(
            " {} (d del · D clear) ",
            state.i18n.tf(
                "inbox.notifications_title",
                &[("count", &state.notifications.len().to_string())]
            )
        ));

    if state.notifications.is_empty() {
        frame.render_widget(
            Paragraph::new(state.i18n.t("inbox.empty_notifications"))
                .block(notif_block)
                .wrap(Wrap { trim: true }),
            panes[0],
        );
    } else {
        let items: Vec<ListItem> = state
            .notifications
            .iter()
            .map(|n| ListItem::new(format!("[{}] {}", n.issued_on, n.description)))
            .collect();
        let mut lstate = ListState::default();
        lstate.select(Some(state.notif_cursor.min(state.notifications.len() - 1)));
        frame.render_stateful_widget(
            List::new(items).block(notif_block).highlight_style(
                Style::default()
                    .bg(state.theme.selection_bg)
                    .fg(state.theme.selection_fg)
                    .add_modifier(Modifier::BOLD),
            ),
            panes[0],
            &mut lstate,
        );
    }

    let news_panes = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(panes[1]);

    let news_border = if state.inbox_focus == InboxFocus::NewsList {
        state.theme.border_focused
    } else {
        state.theme.border
    };
    let news_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(news_border))
        .title(format!(" {} ", state.i18n.t("inbox.news_title")));

    if state.news.is_empty() {
        frame.render_widget(
            Paragraph::new(state.i18n.t("inbox.empty_news"))
                .block(news_block)
                .wrap(Wrap { trim: true }),
            news_panes[0],
        );
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(state.theme.border)),
            news_panes[1],
        );
    } else {
        let items: Vec<ListItem> = state
            .news
            .iter()
            .map(|n| ListItem::new(format!("{} — {}", n.date, n.title)))
            .collect();
        let mut lstate = ListState::default();
        let sel = state.news_cursor.min(state.news.len() - 1);
        lstate.select(Some(sel));
        frame.render_stateful_widget(
            List::new(items).block(news_block).highlight_style(
                Style::default()
                    .bg(state.theme.selection_bg)
                    .fg(state.theme.selection_fg)
                    .add_modifier(Modifier::BOLD),
            ),
            news_panes[0],
            &mut lstate,
        );

        let item = &state.news[sel];
        let body = vec![
            Line::styled(
                item.title.clone(),
                Style::default()
                    .fg(state.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::styled(
                format!("{} · {}", item.date, item.author),
                Style::default().fg(state.theme.muted),
            ),
            Line::raw(""),
            Line::raw(item.body.clone()),
        ];
        frame.render_widget(
            Paragraph::new(body)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(state.theme.border)),
                )
                .wrap(Wrap { trim: false }),
            news_panes[1],
        );
    }
}
