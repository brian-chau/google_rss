// Standard libraries
use std::error::Error;
use std::io;
use std::time::Duration;

// Project libraries
use crossterm::{
    event::{self, Event, KeyCode},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    style::{Color, Style},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
};
use readabilityrs::{Readability};
use reqwest::blocking::{Client, RequestBuilder};
use rss::Channel;
use scraper::{Html, Selector};
use serde_json::{json, Value};

#[derive(Clone)]
struct Article {
    title: String,
    google_redirect_url: String,
}

#[derive(Clone)]
enum View {
    Feed,
    Article,
}

#[derive(Clone)]
struct App {
    items: Vec<Article>,
    selected: usize,
    view: View,
    html: String,
}

fn fetch_feed() -> Result<Vec<Article>, Box<dyn Error>> {
    let url: &str = "https://news.google.com/rss";

    let response: String = reqwest::blocking::get(url)?.text()?;
    let channel: Channel = Channel::read_from(response.as_bytes())?;

    let items: Vec<Article> = channel
        .items()
        .iter()
        .map(|item| {
            let title: &str = item.title().unwrap_or("No title");
            let link: &str = item.link().unwrap_or("");
            Article {
                title: String::from(title),
                google_redirect_url: String::from(link),
            }
        })
        .collect();

    Ok(items)
}

fn ui(frame: &mut Frame, app: &mut App) {
    match app.view {
        View::Feed => render_feed(frame, app),
        View::Article => render_article(frame, app),
    }
}

fn render_feed(frame: &mut Frame, app: &mut App) {
    let size: ratatui::prelude::Rect = frame.area();

    let list_items: Vec<ListItem> = app
        .items
        .iter()
        .map(|i| ListItem::new(i.clone().title.clone()))
        .collect();

    let mut state: ListState = ListState::default();
    state.select(Some(app.selected));

    let list: List<'_> = List::new(list_items)
        .block(
            Block::default()
                .title("Google News Feed")
                .borders(Borders::ALL),
        )
        .highlight_style(Style::default().bg(Color::Blue))
        .highlight_symbol(">> ");

    frame.render_stateful_widget(list, size, &mut state);
}

fn render_article(frame: &mut Frame, app: &App) {
    let html: &str = app.html.as_str();
    let reader: Readability = Readability::new(html, None, None).unwrap();
    let opt_article: Option<readabilityrs::Article> = reader.parse();
    match opt_article {
        Some(article) => {
            let content: String = article.content.unwrap();

            let paragraph: Paragraph<'_> = Paragraph::new(content)
                .block(
                    Block::default()
                        .title("Article (← back)")
                        .borders(Borders::ALL),
                )
                .wrap(ratatui::widgets::Wrap { trim: true });

            frame.render_widget(paragraph, frame.area());
        }
        None => {
            let content: &str = html;
            let paragraph: Paragraph<'_> = Paragraph::new(content)
                .block(
                    Block::default()
                        .title("Article (← back)")
                        .borders(Borders::ALL),
                )
                .wrap(ratatui::widgets::Wrap { trim: true });

            frame.render_widget(paragraph, frame.area());
        }
    }
}

fn fetch_article(google_redirect_url: String) -> Result<String, Box<dyn Error>> {
    let client: Client = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/132.0.0.0 Safari/537.36")
        .build()?;

    // 2. GET the RSS page and parse the data attribute
    let resp: String = client.get(google_redirect_url).send()?.text()?;
    let document: Html = Html::parse_document(&resp);
    let selector: Selector = Selector::parse("c-wiz[data-p]").unwrap();

    let data_p: &str = document
        .select(&selector)
        .next()
        .and_then(|el| el.value().attr("data-p"))
        .ok_or("Could not find data-p attribute")?;

    // 3. Clean and parse JSON from the attribute
    let json_ready: String = data_p.replace("%.@.", "[\"garturlreq\",");
    let obj: Vec<Value> = serde_json::from_str(&json_ready)?;

    // Construct the inner payload: obj[:-6] + obj[-2:]
    let len: usize = obj.len();
    let mut sliced_obj = obj[..len - 6].to_vec();
    sliced_obj.extend_from_slice(&obj[len - 2..]);

    // 4. Prepare the BatchExecute payload
    let f_req = json!([
        [
            ["Fbv4je", serde_json::to_string(&sliced_obj)?, "null", "generic"]
        ]
    ]);

    let params: [(&str, _); 1] = [("f.req", f_req.to_string())];

    // 5. POST to Google News BatchExecute
    let url: &str = "https://news.google.com/_/DotsSplashUi/data/batchexecute";
    let builder: RequestBuilder = client.post(url);
    let post_resp = builder
        .form(&params)
        .send()?
        .text()?;

    // 6. Parse the response (stripping the XSSI prefix)
    let cleaned_response: String = post_resp.replace(")]}'\n", "");
    let outer_array: Value = serde_json::from_str(&cleaned_response)?;

    // Access the specific indices to find the article URL
    let array_string: &str = outer_array[0][2].as_str().ok_or("Invalid response format")?;
    let final_data: Value = serde_json::from_str(array_string)?;
    let article_url: &str = final_data[1].as_str().ok_or("Article URL not found")?;

    // 1. Fetch the HTML
    let html: String = reqwest::blocking::get(article_url)?.text()?;

    // 2. Initialize Readability (HTML, Base URL, Options)
    // Base URL helps resolve relative image/link paths
    let readability: Readability = Readability::new(&html, Some(url), None)?;

    if let Some(article) = readability.parse() {
        Ok(String::from(article.text_content.unwrap_or_default()))
    } else {
        Ok(String::from(""))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    // setup terminal
    enable_raw_mode()?;
    let mut stdout: io::Stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend: CrosstermBackend<io::Stdout> = CrosstermBackend::new(stdout);
    let mut terminal: Terminal<CrosstermBackend<io::Stdout>> = Terminal::new(backend)?;

    // load data
    let items: Vec<Article> = fetch_feed()?;

    let mut app: App = App {
        items,
        selected: 0,
        view: View::Feed,
        html: String::from(""),
    };

    // main loop
    loop {
        terminal.draw(|frame| {
            ui(frame, &mut app);
        })?;

        // input handling
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Down => {
                        if app.selected < app.items.len() - 1 {
                            app.selected += 1;
                        }
                    }
                    KeyCode::Up => {
                        if app.selected > 0 {
                            app.selected -= 1;
                        }
                    }
                    KeyCode::Enter => {
                        // Fetch the article once the user presses Enter, rather than within the "render_article" function, so as to avoid re-fetching the article every 200ms
                        let google_redirect_url: String =
                            app.items[app.selected].clone().google_redirect_url;
                        terminal.clear()?;
                        app.html = fetch_article(google_redirect_url).unwrap();
                        app.view = View::Article;
                    }
                    // Go back to list
                    KeyCode::Left => {
                        app.view = View::Feed;
                    }
                    _ => {}
                }
            }
        }
    }

    // restore terminal
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    Ok(())
}
