use std::io::{self, Stdout};

use anyhow::{Context, Result};

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{
        disable_raw_mode,
        enable_raw_mode,
        EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};

use ratatui::{
    backend::CrosstermBackend,
    layout::{
        Constraint,
        Direction,
        Layout,
        Rect,
    },
    style::Style,
    widgets::{
        Block,
        Borders,
        Paragraph,
    },
    Frame, Terminal,
};

use ratatui_image::{
    picker::Picker,
    protocol::StatefulProtocol,
    Resize,
    StatefulImage,
};

use image::{DynamicImage, imageops::FilterType};

use crate::{
    cli::WallyConfig,
    downloader,
    sources::Wallpaper,
    wallpaper,
};


pub struct App {
    wallpapers: Vec<Wallpaper>,
    images: Vec<StatefulProtocol>,

    current: usize,

    selected: Vec<bool>,

    directory: String,
}


impl App {
    pub fn new(
        wallpapers: Vec<Wallpaper>,
        images: Vec<StatefulProtocol>,
        directory: String,
    ) -> Self {

        let selected =
            vec![false; wallpapers.len()];

        Self {
            wallpapers,
            images,
            current: 0,
            selected,
            directory,
        }
    }



    fn next(&mut self) {

        if self.wallpapers.is_empty() {
            return;
        }

        self.current =
            (self.current + 1)
                % self.wallpapers.len();
    }


    fn previous(&mut self) {

        if self.wallpapers.is_empty() {
            return;
        }

        if self.current == 0 {

            self.current =
                self.wallpapers.len() - 1;

        } else {

            self.current -= 1;

        }
    }



    fn toggle_selected(&mut self) {

        if let Some(value) =
            self.selected
                .get_mut(self.current)
        {

            *value = !*value;

        }
    }


    fn selected_count(&self) -> usize {

        self.selected
            .iter()
            .filter(|&&value| value)
            .count()

    }



    fn current_wallpaper(
        &self,
    ) -> Option<&Wallpaper> {

        self.wallpapers
            .get(self.current)

    }




    fn download_targets(
        &self,
    ) -> Vec<&Wallpaper> {



        if self.selected_count() == 0 {

            return self
                .current_wallpaper()
                .into_iter()
                .collect();

        }



        self.wallpapers
            .iter()
            .enumerate()
            .filter_map(
                |(index, wallpaper)| {

                    if self.selected[index] {

                        Some(wallpaper)

                    } else {

                        None

                    }

                },
            )
            .collect()

    }
}



pub async fn run_random(
    config: WallyConfig,
) -> Result<()> {
    let picker =
        Picker::from_query_stdio()
            .context(
                "Failed to detect terminal graphics protocol",
            )?;

    enable_raw_mode()?;

    let mut stdout = io::stdout();

    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;

    let backend =
        CrosstermBackend::new(stdout);

    let mut terminal =
        Terminal::new(backend)?;

    let result =
        run_random_app(
            &mut terminal,
            config,
            picker,
        )
        .await;

    disable_raw_mode()?;

    execute!(
        terminal.backend_mut(),
        cursor::Show,
        LeaveAlternateScreen
    )?;

    terminal.show_cursor()?;

    result
}



async fn run_random_app(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    config: WallyConfig,
    picker: Picker,
) -> Result<()> {
    loop {
        // Clear the previous graphic and reset the terminal's drawing buffers before loading.
        terminal.clear()?;
        terminal.draw(|frame| {
            frame.render_widget(
                Paragraph::new(" Loading wallpaper…")
                    .block(Block::bordered().title(" Random Wallpaper ")),
                frame.area(),
            );
        })?;

        let wallpaper = fetch_random_wallpaper(&config).await?;
        let preview = downloader::load_previews(std::slice::from_ref(&wallpaper), false)
            .await?
            .into_iter()
            .next()
            .context("Failed to load wallpaper preview")?;
        let mut protocol = picker.new_resize_protocol(preview);

        let footer_text = format!(
            " ID: {}    {} × {}    {}\n\n\
             N / → Next random    \
             ENTER Download    \
             D Download    \
             S Set wallpaper    \
             Q Quit",
            wallpaper.id, wallpaper.dimension_x, wallpaper.dimension_y, wallpaper.file_type,
        );

        loop {
            terminal.draw(|frame| {
                let chunks = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([
                        Constraint::Length(3),
                        Constraint::Min(1),
                        Constraint::Length(6),
                    ])
                    .split(frame.area());

                let header = Paragraph::new(" WALLY  •  RANDOM ")
                    .block(Block::bordered().title(" Random Wallpaper "));
                frame.render_widget(header, chunks[0]);
                render_preview(frame, chunks[1], Some(&mut protocol));

                let footer = Paragraph::new(footer_text.as_str())
                    .block(Block::bordered().title(" Controls "));
                frame.render_widget(footer, chunks[2]);
            })?;

            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }

            match key.code {
                KeyCode::Char('n' | 'N') | KeyCode::Right => break,
                KeyCode::Enter | KeyCode::Char('d' | 'D') => {
                    download_random_current(&wallpaper, &config.directory).await?;
                    terminal.clear()?;
                }
                KeyCode::Char('s' | 'S') => {
                    set_random_current(&wallpaper, &config.directory).await?;
                    terminal.clear()?;
                }
                KeyCode::Char('q' | 'Q') | KeyCode::Esc => return Ok(()),
                _ => {}
            }
        }
    }
}

fn render_preview(frame: &mut Frame<'_>, area: Rect, protocol: Option<&mut StatefulProtocol>) {
    let block = Block::bordered().title(" Preview ");
    let image_area = block.inner(area);
    frame.render_widget(block, area);

    if let Some(protocol) = protocol {
        let image = StatefulImage::new().resize(Resize::Scale(Some(FilterType::Triangle)));
        frame.render_stateful_widget(image, image_area, protocol);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use ratatui::{backend::TestBackend, style::Color};

    #[test]
    fn preview_fills_available_area_as_terminal_resizes() -> Result<()> {
        let image = RgbImage::from_pixel(20, 20, Rgb([200, 50, 25]));
        let mut protocol = Picker::halfblocks().new_resize_protocol(image.into());
        let mut terminal = Terminal::new(TestBackend::new(20, 11))?;

        for (width, height) in [(20, 11), (40, 21), (16, 9)] {
            terminal.backend_mut().resize(width, height);
            terminal.draw(|frame| {
                let area = frame.area();
                render_preview(frame, area, Some(&mut protocol));
            })?;

            let buffer = terminal.backend().buffer();
            let edge = buffer.cell((width - 2, height - 2)).unwrap();
            assert_eq!(edge.bg, Color::Rgb(200, 50, 25));
        }
        Ok(())
    }
}

async fn fetch_random_wallpaper(config: &WallyConfig) -> Result<Wallpaper> {
    let wallpapers = match config.source {
        crate::cli::Source::Wallhaven => {
            crate::sources::wallhaven::search(config, false).await?.data
        }
        crate::cli::Source::Konachan => crate::sources::konachan::search(config, false).await?,
        crate::cli::Source::Danbooru => crate::sources::danbooru::search(config, false).await?,
        crate::cli::Source::Both => crate::search_both(config, false).await?,
    };

    wallpapers
        .into_iter()
        .next()
        .context("No new random wallpapers found")
}


async fn download_random_current(
    wallpaper: &Wallpaper,
    directory: &str,
) -> Result<()> {
    disable_raw_mode()?;

    let mut stdout =
        io::stdout();

    execute!(
        stdout,
        cursor::Show,
        LeaveAlternateScreen
    )?;

    println!();
    println!(
        "⬇ Downloading wallpaper {}...",
        wallpaper.id
    );

    downloader::download_wallpaper(
        wallpaper,
        directory,
    )
    .await?;

    println!();
    println!(
        "✓ Download complete!"
    );
    println!();
    println!(
        "Press ENTER to return to Wally..."
    );

    let mut input =
        String::new();

    io::stdin()
        .read_line(&mut input)
        .ok();

    enable_raw_mode()?;

    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;

    Ok(())
}



async fn set_random_current(
    wallpaper: &Wallpaper,
    directory: &str,
) -> Result<()> {
    disable_raw_mode()?;

    let mut stdout =
        io::stdout();

    execute!(
        stdout,
        cursor::Show,
        LeaveAlternateScreen
    )?;

    println!();
    println!(
        "⬇ Downloading wallpaper {}...",
        wallpaper.id
    );

    let path =
        downloader::download_wallpaper(
            wallpaper,
            directory,
        )
        .await?;

    println!();
    println!(
        "🖥 Setting wallpaper..."
    );

    wallpaper::set_wallpaper(
        &path,
    )
    .await?;

    println!();
    println!(
        "✓ Wallpaper set successfully!"
    );
    println!();
    println!(
        "Press ENTER to return to Wally..."
    );

    let mut input =
        String::new();

    io::stdin()
        .read_line(&mut input)
        .ok();

    enable_raw_mode()?;

    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;

    Ok(())
}


pub async fn run(
    wallpapers: Vec<Wallpaper>,
    images: Vec<DynamicImage>,
    directory: String,
) -> Result<()> {


    let picker =
        Picker::from_query_stdio()
            .context(
                "Failed to detect terminal graphics protocol",
            )?;



    let protocols =
        images
            .into_iter()
            .map(
                |image| {
                    picker.new_resize_protocol(image)
                },
            )
            .collect::<Vec<_>>();


    enable_raw_mode()?;


    let mut stdout =
        io::stdout();


    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;


    let backend =
        CrosstermBackend::new(stdout);


    let mut terminal =
        Terminal::new(backend)?;


    terminal.clear()?;


    let result =
        run_app(
            &mut terminal,
            wallpapers,
            protocols,
            directory,
        )
        .await;



    disable_raw_mode()?;


    execute!(
        terminal.backend_mut(),
        cursor::Show,
        LeaveAlternateScreen
    )?;


    terminal.show_cursor()?;


    result
}



async fn run_app(
    terminal:
        &mut Terminal<
            CrosstermBackend<Stdout>
        >,

    wallpapers:
        Vec<Wallpaper>,

    images:
        Vec<StatefulProtocol>,

    directory:
        String,
) -> Result<()> {

    let mut app =
        App::new(
            wallpapers,
            images,
            directory,
        );


    loop {


        terminal.draw(
            |frame| {

                let area =
                    frame.area();



                let chunks =
                    Layout::default()
                        .direction(
                            Direction::Vertical
                        )
                        .constraints([
                            Constraint::Length(3),
                            Constraint::Min(1),
                            Constraint::Length(6),
                        ])
                        .split(area);



                let position =
                    if app.wallpapers.is_empty() {

                        "0 / 0".to_string()

                    } else {

                        format!(
                            "{} / {}",
                            app.current + 1,
                            app.wallpapers.len()
                        )

                    };


                let header =
                    Paragraph::new(
                        format!(
                            " WALLY  •  Wallhaven                         {} ",
                            position
                        ),
                    )
                    .block(
                        Block::default()
                            .borders(
                                Borders::ALL
                            )
                            .title(
                                " Wallpaper Browser "
                            ),
                    );


                frame.render_widget(
                    header,
                    chunks[0],
                );


                render_preview(frame, chunks[1], app.images.get_mut(app.current));


                let wallpaper =
                    app.current_wallpaper();


                let footer_text =
                    if let Some(wallpaper) =
                        wallpaper
                    {

                        let status =
                            if app.selected[
                                app.current
                            ] {

                                "✓ SELECTED"

                            } else {

                                "Not selected"

                            };


                        format!(
                            " ID: {}    {} × {}    {}\n\
                             Status: {}    Selected: {}\n\
                             \n\
                             ← → Navigate    \
                             SPACE Select    \
                             ENTER Download    \
                             D Download current    \
                             S Set wallpaper    \
                             Q Quit",

                            wallpaper.id,

                            wallpaper.dimension_x,

                            wallpaper.dimension_y,

                            wallpaper.file_type,

                            status,

                            app.selected_count(),
                        )

                    } else {

                        "No wallpapers found."
                            .to_string()

                    };


                let footer =
                    Paragraph::new(
                        footer_text
                    )
                    .style(
                        Style::default()
                    )
                    .block(
                        Block::default()
                            .borders(
                                Borders::ALL
                            )
                            .title(
                                " Controls "
                            ),
                    );


                frame.render_widget(
                    footer,
                    chunks[2],
                );

            },
        )?;



        if event::poll(
            std::time::Duration::from_millis(
                100
            ),
        )? {

            if let Event::Key(key) =
                event::read()?
            {

                match key.code {

                    /*
                     * PREVIOUS
                     */

                    KeyCode::Left |
                    KeyCode::Char('a') => {

                        app.previous();

                    }


                    /*
                     * NEXT
                     */

                    KeyCode::Right => {

                        app.next();

                    }


                    /*
                     * SELECT
                     */

                    KeyCode::Char(' ') => {

                        app.toggle_selected();

                    }


                    /*
                     * ENTER
                     *
                     * Download selected/current.
                     */

                    KeyCode::Enter => {

                        download_selected(
                            &app
                        )
                        .await?;

                        terminal.clear()?;

                    }


                    /*
                     * D
                     *
                     * Download current.
                     */

                    KeyCode::Char('D') |
                    KeyCode::Char('d') => {

                        download_current(
                            &app
                        )
                        .await?;

                        terminal.clear()?;

                    }


                    /*
                     * S
                     *
                     * Download current
                     * and set as wallpaper.
                     */

                    KeyCode::Char('S') |
                    KeyCode::Char('s') => {

                        set_current_wallpaper(
                            &app
                        )
                        .await?;

                        terminal.clear()?;

                    }


                    /*Q
                     * QUIT
                     */

                    KeyCode::Char('q') |
                    KeyCode::Char('Q') |
                    KeyCode::Esc => {

                        break;

                    }


                    _ => {}

                }

            }

        }

    }


    Ok(())
}



async fn download_selected(
    app: &App,
) -> Result<()> {

    disable_raw_mode()?;


    let mut stdout =
        io::stdout();


    execute!(
        stdout,
        cursor::Show,
        LeaveAlternateScreen
    )?;


    println!();

    println!(
        "╭──────────────────────────────────────────╮"
    );

    println!(
        "│              WALLY DOWNLOAD              │"
    );

    println!(
        "╰──────────────────────────────────────────╯"
    );

    println!();


    println!(
        "📁 Directory: {}",
        app.directory
    );

    println!();


    let targets =
        app.download_targets();


    println!(
        "⬇ Downloading {} wallpaper(s)...",
        targets.len()
    );

    println!();


    for wallpaper in targets {

        downloader::download_wallpaper(
            wallpaper,
            &app.directory,
        )
        .await?;

    }


    println!();

    println!(
        "✓ Download complete!"
    );

    println!();

    println!(
        "Press ENTER to return to Wally..."
    );


    let mut input =
        String::new();


    io::stdin()
        .read_line(&mut input)
        .ok();


    /*
     * Возвращаем TUI.
     */

    enable_raw_mode()?;


    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;


    Ok(())
}



async fn download_current(
    app: &App,
) -> Result<()> {

    let Some(wallpaper) =
        app.current_wallpaper()
    else {

        return Ok(());

    };


    disable_raw_mode()?;


    let mut stdout =
        io::stdout();


    execute!(
        stdout,
        cursor::Show,
        LeaveAlternateScreen
    )?;


    println!();

    println!(
        "╭──────────────────────────────────────────╮"
    );

    println!(
        "│          WALLY QUICK DOWNLOAD            │"
    );

    println!(
        "╰──────────────────────────────────────────╯"
    );

    println!();


    println!(
        "📁 Directory: {}",
        app.directory
    );


    println!(
        "🖼 Wallpaper: {}",
        wallpaper.id
    );


    println!();


    downloader::download_wallpaper(
        wallpaper,
        &app.directory,
    )
    .await?;


    println!();

    println!(
        "✓ Download complete!"
    );

    println!();

    println!(
        "Press ENTER to return to Wally..."
    );


    let mut input =
        String::new();


    io::stdin()
        .read_line(&mut input)
        .ok();



    enable_raw_mode()?;


    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;


    Ok(())
}



async fn set_current_wallpaper(
    app: &App,
) -> Result<()> {

    let Some(wallpaper) =
        app.current_wallpaper()
    else {

        return Ok(());

    };


    disable_raw_mode()?;


    let mut stdout =
        io::stdout();


    execute!(
        stdout,
        cursor::Show,
        LeaveAlternateScreen
    )?;


    println!();

    println!(
        "╭──────────────────────────────────────────╮"
    );

    println!(
        "│             WALLY WALLPAPER              │"
    );

    println!(
        "╰──────────────────────────────────────────╯"
    );

    println!();


    println!(
        "📁 Directory: {}",
        app.directory
    );

    println!(
        "🖼 Wallpaper: {}",
        wallpaper.id
    );

    println!();



    println!("⬇ Downloading wallpaper...");

    let path =
        downloader::download_wallpaper(
            wallpaper,
            &app.directory,
        )
        .await?;


    println!();



    println!("🖥 Setting wallpaper...");

    wallpaper::set_wallpaper(
        &path
    )
    .await?;


    println!();

    println!(
        "✓ Wallpaper set successfully!"
    );

    println!();

    println!(
        "Press ENTER to return to Wally..."
    );


    let mut input =
        String::new();


    io::stdin()
        .read_line(&mut input)
        .ok();



    enable_raw_mode()?;


    execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide
    )?;


    Ok(())
}
