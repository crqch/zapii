use scraper::{Html, Selector};

use crate::api::models::{NewsItem, NewsPage};
use crate::api::parsers::prototype::clean_text;

pub fn parse_news_html(html: &str, requested_page: u32) -> NewsPage {
    let doc = Html::parse_document(html);
    let mut page = NewsPage {
        current_page: requested_page.max(1),
        ..Default::default()
    };

    let item_sel = Selector::parse(".od-news-item").unwrap();
    let h3_sel = Selector::parse("h3").unwrap();
    let date_sel = Selector::parse(".od-news-date").unwrap();
    let author_sel = Selector::parse(".od-news-author").unwrap();
    let body_sel = Selector::parse("div.my-3").unwrap();

    for el in doc.select(&item_sel) {
        let id = el
            .value()
            .attr("id")
            .and_then(|s| s.strip_prefix("od-news-"))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let title = el
            .select(&h3_sel)
            .next()
            .map(|e| clean_text(&e.text().collect::<String>()))
            .unwrap_or_default();
        let date = el
            .select(&date_sel)
            .next()
            .map(|e| clean_text(&e.text().collect::<String>()))
            .unwrap_or_default();
        let author = el
            .select(&author_sel)
            .next()
            .map(|e| clean_text(&e.text().collect::<String>()))
            .unwrap_or_default();
        let body = el
            .select(&body_sel)
            .next()
            .map(|e| clean_text(&e.text().collect::<String>()))
            .unwrap_or_default();

        if !title.is_empty() || !body.is_empty() {
            page.items.push(NewsItem {
                id,
                title,
                date,
                author,
                body,
            });
        }
    }

    if let Ok(prev_sel) = Selector::parse("ul.pagination li.prev") {
        if let Some(el) = doc.select(&prev_sel).next() {
            page.has_prev = !el.value().classes().any(|c| c == "disabled");
        }
    }
    if let Ok(next_sel) = Selector::parse("ul.pagination li.next") {
        if let Some(el) = doc.select(&next_sel).next() {
            page.has_next = !el.value().classes().any(|c| c == "disabled");
        }
    }
    if let Ok(act_sel) = Selector::parse("ul.pagination li.active a") {
        if let Some(el) = doc.select(&act_sel).next() {
            if let Ok(p) = clean_text(&el.text().collect::<String>()).parse::<u32>() {
                page.current_page = p;
            }
        }
    }

    page
}
