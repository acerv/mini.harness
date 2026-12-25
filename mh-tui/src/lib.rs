// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal UI of `mh`: the conversation on the left, its tree on the
//! right, the prompt under the conversation.

pub mod app;
pub mod ask;
mod footer;
pub mod history;
pub mod input;
pub mod markdown;
pub mod model;
mod terminal;
pub mod text;
mod theme;
pub mod tool_view;
pub mod transcript;
pub mod tree;
pub mod update;

use std::process::ExitCode;
use std::time::Duration;

use mh_cli::{PromptSaver, PromptStats, Session, Setup, Signals};
use mh_core::tools::Question;
use mh_core::{Agent, Command, Error};
use ratatui::crossterm::event::Event;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};

use app::{Action, App, StatusInfo};
use history::History;
use model::Conversation;
use terminal::{Events, Screen};
use update::Update;

/// How often the screen moves while the agent works, for the spinner.
const TICK: Duration = Duration::from_millis(80);

/// Talk with the agent of `setup` until the user leaves or a signal
/// comes.
pub async fn run(setup: Setup, mut signals: Signals) -> Result<ExitCode, Error> {
    let Setup {
        mut agent,
        mut session,
        diffs,
        commands,
        warnings,
    } = setup;
    let mut conversation = Conversation::default();
    for warning in &warnings {
        conversation.notice(&format!("warning: {warning}"));
    }
    conversation.restore(agent.history(), &diffs);
    let status = StatusInfo {
        model: agent.model().to_owned(),
        thinking: agent.thinking(),
        context: session.as_ref().map_or(0, Session::context),
        compact_at: agent.auto_compact(),
        usage: session.as_ref().map(Session::usage).unwrap_or_default(),
    };
    let history = mh_cli::config::history_path().map_or_else(History::default, History::load);
    let (asker, questions) = mpsc::unbounded_channel();
    agent = agent.with_asker(asker);
    let mut ui = Ui {
        screen: Screen::new()?,
        events: Events::spawn(),
        questions,
        app: App::new(conversation, status, history),
    };
    loop {
        ui.draw()?;
        let action = tokio::select! {
            _ = signals.recv() => Action::Quit,
            event = ui.events.next() => ui.handle(event)?,
        };
        let quit = match action {
            Action::Submit(text) => {
                let prompt = Prompt {
                    agent: &mut agent,
                    session: session.as_mut(),
                    commands: &commands,
                    signals: &mut signals,
                };
                prompt.run(&mut ui, &text).await?
            }
            Action::Quit => true,
            Action::Answer(_) | Action::Cancel | Action::None => false,
        };
        if quit {
            return Ok(ExitCode::SUCCESS);
        }
    }
}

/// The terminal, what it shows and what the user does there.
struct Ui {
    screen: Screen,
    events: Events,
    /// The questions of the agent.
    questions: mpsc::UnboundedReceiver<Question>,
    app: App,
}

impl Ui {
    fn draw(&mut self) -> Result<(), Error> {
        let app = &mut self.app;
        self.screen.0.draw(|frame| app.draw(frame))?;
        Ok(())
    }

    /// What the user asks with `event` and the ones already waiting after
    /// it, up to the first that asks for more than a draw. A terminal that
    /// is gone asks to quit.
    fn handle(&mut self, event: Option<std::io::Result<Event>>) -> Result<Action, Error> {
        let mut event = event;
        loop {
            let action = match event {
                Some(event) => self.app.handle(event?),
                None => Action::Quit,
            };
            if action != Action::None {
                return Ok(action);
            }
            match self.events.try_next() {
                Some(next) => event = Some(next),
                None => return Ok(Action::None),
            }
        }
    }
}

/// What a prompt runs with.
struct Prompt<'a> {
    agent: &'a mut Agent,
    session: Option<&'a mut Session>,
    commands: &'a [Command],
    signals: &'a mut Signals,
}

impl Prompt<'_> {
    /// Run the prompt `text` while the screen stays live, and save it.
    /// Returns whether the user or a signal asked to quit.
    async fn run(self, ui: &mut Ui, text: &str) -> Result<bool, Error> {
        let Prompt {
            agent,
            session,
            commands,
            signals,
        } = self;
        let expanded = mh_core::expand_command(commands, text);
        agent.set_plan(ui.app.plan());
        ui.app.start_prompt(text);
        let mut saver = PromptSaver::new(session, agent.history());
        let mut stats = PromptStats::default();
        let steering = agent.steering();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut quit = false;
        let mut outcome = None;
        let mut asked: Option<Question> = None;
        {
            let prompt = agent.prompt(expanded.as_deref().unwrap_or(text), |event| {
                saver.on_event(&event);
                stats.on_event(&event);
                if let Some(update) = Update::from_event(event) {
                    let _ = tx.send(update);
                }
            });
            tokio::pin!(prompt);
            let mut ticker = interval(TICK);
            ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    _ = signals.recv() => {
                        quit = true;
                        break;
                    }
                    event = ui.events.next() => match ui.handle(event)? {
                        Action::Cancel => break,
                        Action::Quit => {
                            quit = true;
                            break;
                        }
                        Action::Submit(text) => {
                            steering.push(text.clone());
                            ui.app.queue(text);
                        }
                        Action::Answer(answer) => {
                            if let Some(question) = asked.take() {
                                question.answer(answer);
                            }
                        }
                        Action::None => {}
                    },
                    Some(update) = rx.recv() => apply_all(update, &mut rx, &mut ui.app),
                    // After the updates, so that its call shows first.
                    Some(question) = ui.questions.recv() => {
                        ui.app.ask(&question.text, &question.options);
                        asked = Some(question);
                    }
                    res = &mut prompt => {
                        outcome = Some(res);
                        break;
                    }
                    _ = ticker.tick() => {}
                }
                ui.draw()?;
            }
        }
        while let Ok(update) = rx.try_recv() {
            ui.app.apply(update);
        }
        // Those of a cancelled prompt stay unanswered.
        while ui.questions.try_recv().is_ok() {}
        if let Err(err) = saver.finish(agent.history(), stats.usage, stats.context) {
            ui.app
                .notice(&format!("warning: could not save session: {err}"));
        }
        match outcome {
            Some(Ok(_)) => ui.app.end_prompt(None),
            Some(Err(err)) => ui.app.end_prompt(Some(&err.to_string())),
            None => {
                ui.app.end_prompt(None);
                ui.app.notice("stopped");
            }
        }
        // The messages that did not join wait in the editor.
        ui.app.restore_queued(steering.take());
        Ok(quit)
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
