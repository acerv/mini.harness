// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal UI of `mh`: the conversation on the left, its tree on the
//! right, the prompt under the conversation.

pub mod app;
pub mod ask;
mod chat;
mod clipboard;
pub mod complete;
mod footer;
pub mod history;
pub mod input;
pub mod logo;
pub mod markdown;
pub mod model;
pub mod picker;
pub mod search;
pub mod slash;
mod snapshot;
mod terminal;
pub mod text;
mod theme;
pub mod tool_view;
pub mod transcript;
pub mod tree;
pub mod undo;
pub mod update;

use std::process::ExitCode;
use std::time::Duration;

use mh_cli::config::Theme;
use mh_cli::{Session, Setup, Signals};
use mh_core::tools::Question;
use mh_core::{Error, Steering};
use ratatui::crossterm::event::Event;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval, sleep};

use app::{Action, App, StatusInfo};
use chat::Chat;
use history::History;
use model::Conversation;
use slash::SlashCommand;
use terminal::{Events, Screen};
use undo::Files;
use update::Update;

/// How often the screen moves while the agent works, for the spinner.
const TICK: Duration = Duration::from_millis(80);

/// Talk with the agent of `setup` until the user leaves or a signal
/// comes.
pub async fn run(setup: Setup, signals: Signals) -> Result<ExitCode, Error> {
    let Setup {
        agent,
        session,
        diffs,
        commands,
        warnings,
        adapters,
        pick_session,
        credential,
        agents,
        notify,
        theme,
    } = setup;
    let cwd = std::env::current_dir()?;
    let mut conversation = Conversation::default();
    let hidden = (commands.iter().map(|c| &c.name))
        .chain(agent.skills().iter().map(|s| &s.name))
        .filter(|name| slash::is_builtin(name))
        .map(|name| format!("/{name} runs the command of mh, not your {name}"));
    for warning in warnings.iter().cloned().chain(hidden) {
        conversation.notice(&format!("warning: {warning}"));
    }
    let fork = session.as_ref().and_then(Session::fork_point);
    conversation.restore(agent.history(), &diffs, fork);
    let status = StatusInfo {
        model: agent.model().to_owned(),
        thinking: agent.thinking(),
        context: session.as_ref().map_or(0, Session::context),
        compact_at: agent.auto_compact(),
        usage: session.as_ref().map(Session::usage).unwrap_or_default(),
    };
    let info = vec![
        logo::auth(agent.model(), credential.as_ref()),
        logo::context(&agents, &commands, agent.skills()),
        logo::session(session.as_ref(), agent.history().len()),
    ];
    let history = mh_cli::config::history_path().map_or_else(History::default, History::load);
    let (asker, questions) = mpsc::unbounded_channel();
    let mut chat = Chat {
        agent: agent.with_asker(asker),
        session,
        commands,
        signals,
        adapters,
        models: None,
        files: Files::spawn(cwd.clone()).ok(),
        undo_asked: None,
    };
    let mut ui = Ui {
        screen: Screen::new()?,
        events: Events::spawn(),
        questions,
        app: App::new(conversation, status, history),
    };
    ui.app.set_info(info);
    ui.app.set_notify(notify);
    ui.app.set_light(theme == Theme::Light);
    ui.app.complete_files_in(cwd);
    ui.app.complete_custom(&chat.commands, chat.agent.skills());
    ui.draw()?;
    chat.check_thinking(&mut ui).await;
    if pick_session {
        chat.slash(&mut ui, SlashCommand::Resume(None)).await?;
    }
    loop {
        ui.draw()?;
        let message_left = ui.app.message_left();
        let action = tokio::select! {
            _ = chat.signals.recv() => Action::Quit,
            event = ui.events.next() => ui.handle(event)?,
            // Draw again without the message.
            _ = sleep(message_left.unwrap_or_default()), if message_left.is_some() => Action::None,
        };
        let quit = match action {
            Action::Submit(text) => chat.prompt(&mut ui, &text).await?,
            Action::Shell(command) => chat.shell(&mut ui, &command).await?,
            Action::Slash(command) => chat.slash(&mut ui, command).await?,
            Action::PasteImage => {
                // The helpers may take a while.
                match tokio::task::spawn_blocking(clipboard::paste_image).await? {
                    Ok(image) => ui.app.paste_image(image),
                    Err(err) => ui.app.notice(&format!("paste: {err}")),
                }
                false
            }
            Action::Answer(answer) => {
                chat.answer(&mut ui, &answer).await;
                false
            }
            Action::Cancel => {
                chat.cancel(&mut ui);
                false
            }
            Action::Quit => true,
            Action::Copy(_) | Action::None => false,
        };
        if quit {
            break;
        }
    }
    // The full screen goes with the conversation: the last answer stays
    // in the terminal.
    drop(ui);
    if let Some(answer) = chat.last_answer() {
        mh_cli::outln!("{}", mh_cli::printable(answer.trim_end()));
    }
    // The commands left in the background stop with the agent.
    Ok(ExitCode::SUCCESS)
}

/// The terminal, what it shows and what the user does there.
struct Ui {
    screen: Screen,
    events: Events,
    /// The questions of the agent.
    questions: mpsc::UnboundedReceiver<Question>,
    app: App,
}

/// How work driven by [`Ui::drive`] ended.
struct Driven<T> {
    /// What the work returned, `None` when it was stopped.
    outcome: Option<T>,
    /// Whether the user or a signal asked to quit.
    quit: bool,
}

impl Ui {
    fn draw(&mut self) -> Result<(), Error> {
        let app = &mut self.app;
        self.screen.terminal.draw(|frame| app.draw(frame))?;
        self.screen.set_title(app.title())?;
        if let Some(reason) = app.take_bell() {
            self.screen.ring(reason)?;
        }
        Ok(())
    }

    /// What the user asks with `event` and the ones already waiting after
    /// it, up to the first that asks for more than a draw or a copy, which
    /// is done here. A terminal that is gone asks to quit.
    fn handle(&mut self, event: Option<std::io::Result<Event>>) -> Result<Action, Error> {
        let mut event = event;
        loop {
            let action = match event {
                Some(event) => self.app.handle(event?),
                None => Action::Quit,
            };
            match action {
                Action::None => {}
                // Copying is best effort: the terminal may not take it.
                Action::Copy(text) => drop(clipboard::copy(&text)),
                action => return Ok(action),
            }
            match self.events.try_next() {
                Some(next) => event = Some(next),
                None => return Ok(Action::None),
            }
        }
    }

    /// Run `work` while the screen stays live and shows its `updates`,
    /// until it ends, the user stops it, or `signals` come. The messages
    /// sent meanwhile go to `steering`, and the questions of the agent get
    /// the answers of the user.
    async fn drive<T>(
        &mut self,
        signals: &mut Signals,
        steering: &Steering,
        mut updates: mpsc::UnboundedReceiver<Update>,
        work: impl Future<Output = T>,
    ) -> Result<Driven<T>, Error> {
        tokio::pin!(work);
        let mut ticker = interval(TICK);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut asked: Option<Question> = None;
        let mut driven = Driven {
            outcome: None,
            quit: false,
        };
        loop {
            tokio::select! {
                biased;
                _ = signals.recv() => {
                    driven.quit = true;
                    break;
                }
                event = self.events.next() => match self.handle(event)? {
                    Action::Cancel => break,
                    Action::Quit => {
                        driven.quit = true;
                        break;
                    }
                    Action::Submit(text) => {
                        steering.push(text.clone());
                        self.app.queue(text);
                    }
                    Action::Answer(answer) => {
                        if let Some(question) = asked.take() {
                            question.answer(answer);
                        }
                    }
                    Action::Shell(_)
                    | Action::Slash(_)
                    | Action::PasteImage
                    | Action::Copy(_)
                    | Action::None => {}
                },
                Some(update) = updates.recv() => apply_all(update, &mut updates, &mut self.app),
                // After the updates, so that its call shows first.
                Some(question) = self.questions.recv() => {
                    self.app.ask(&question.text, &question.options);
                    asked = Some(question);
                }
                outcome = &mut work => {
                    driven.outcome = Some(outcome);
                    break;
                }
                _ = ticker.tick() => {}
            }
            self.draw()?;
        }
        while let Ok(update) = updates.try_recv() {
            self.app.apply(update);
        }
        // Those of stopped work stay unanswered.
        while self.questions.try_recv().is_ok() {}
        Ok(driven)
    }

    /// End the work that ran with `outcome`, `None` when it was stopped,
    /// and put the messages of `steering` that did not join back in the
    /// editor.
    fn end(&mut self, outcome: Option<Result<(), String>>, steering: &Steering) {
        self.app.end_prompt(outcome);
        self.app.restore_queued(steering.take());
    }
}

/// Apply `first` and the updates already waiting, the pieces of text in a
/// row joined, so that a draw follows many of them.
fn apply_all(first: Update, rx: &mut mpsc::UnboundedReceiver<Update>, app: &mut App) {
    let mut pending = first;
    while let Ok(next) = rx.try_recv() {
        match (&mut pending, next) {
            (Update::TextDelta(all), Update::TextDelta(more))
            | (Update::ReasoningDelta(all), Update::ReasoningDelta(more)) => all.push_str(&more),
            (_, next) => app.apply(std::mem::replace(&mut pending, next)),
        }
    }
    app.apply(pending);
}
