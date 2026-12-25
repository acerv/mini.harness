// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal UI of `mh`: the conversation on the left, its tree on the
//! right, the prompt under the conversation.

pub mod app;
pub mod ask;
mod clipboard;
pub mod complete;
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
use mh_core::tools::{BASH_TOOL, Question};
use mh_core::{Agent, Command, Error, Steering};
use ratatui::crossterm::event::Event;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};

use app::{Action, App, StatusInfo};
use history::History;
use model::Conversation;
use terminal::{Events, Screen};
use update::Update;

/// How often the screen moves while the agent works, for the spinner.
const TICK: Duration = Duration::from_millis(80);

/// The id of the call that shows a command of the user.
const SHELL_CALL: &str = "shell";

/// Talk with the agent of `setup` until the user leaves or a signal
/// comes.
pub async fn run(setup: Setup, signals: Signals) -> Result<ExitCode, Error> {
    let Setup {
        agent,
        session,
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
    let mut chat = Chat {
        agent: agent.with_asker(asker),
        session,
        commands,
        signals,
    };
    let mut ui = Ui {
        screen: Screen::new()?,
        events: Events::spawn(),
        questions,
        app: App::new(conversation, status, history),
    };
    ui.app.complete_files_in(std::env::current_dir()?);
    loop {
        ui.draw()?;
        let action = tokio::select! {
            _ = chat.signals.recv() => Action::Quit,
            event = ui.events.next() => ui.handle(event)?,
        };
        let quit = match action {
            Action::Submit(text) => chat.prompt(&mut ui, &text).await?,
            Action::Shell(command) => chat.shell(&mut ui, &command).await?,
            Action::PasteImage => {
                // The helpers may take a while.
                match tokio::task::spawn_blocking(clipboard::paste_image).await? {
                    Ok(image) => ui.app.paste_image(image),
                    Err(err) => ui.app.notice(&format!("paste: {err}")),
                }
                false
            }
            Action::Quit => true,
            Action::Answer(_) | Action::Cancel | Action::None => false,
        };
        if quit {
            // The commands left in the background stop with the agent.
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
                    Action::Shell(_) | Action::PasteImage | Action::None => {}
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
        match outcome {
            Some(Ok(())) => self.app.end_prompt(None),
            Some(Err(err)) => self.app.end_prompt(Some(&err)),
            None => {
                self.app.end_prompt(None);
                self.app.notice("stopped");
            }
        }
        self.app.restore_queued(steering.take());
    }
}

/// The agent the user talks with, and what its prompts need.
struct Chat {
    agent: Agent,
    session: Option<Session>,
    commands: Vec<Command>,
    signals: Signals,
}

impl Chat {
    /// Run the prompt `text` while the screen stays live, and save it.
    /// Returns whether the user or a signal asked to quit.
    async fn prompt(&mut self, ui: &mut Ui, text: &str) -> Result<bool, Error> {
        let agent = &mut self.agent;
        let expanded = mh_core::expand_command(&self.commands, text);
        agent.set_plan(ui.app.plan());
        for (name, image) in ui.app.take_images(text) {
            agent.attach_image(name, image);
        }
        ui.app.start_prompt(text);
        let mut saver = PromptSaver::new(self.session.as_mut(), agent.history());
        let mut stats = PromptStats::default();
        let steering = agent.steering();
        let (tx, updates) = mpsc::unbounded_channel();
        let prompt = agent.prompt(expanded.as_deref().unwrap_or(text), |event| {
            saver.on_event(&event);
            stats.on_event(&event);
            if let Some(update) = Update::from_event(event) {
                let _ = tx.send(update);
            }
        });
        let driven = ui
            .drive(&mut self.signals, &steering, updates, prompt)
            .await?;
        if let Err(err) = saver.finish(agent.history(), stats.usage, stats.context) {
            ui.app
                .notice(&format!("warning: could not save session: {err}"));
        }
        let outcome = driven
            .outcome
            .map(|res| res.map(drop).map_err(|e| e.to_string()));
        ui.end(outcome, &steering);
        Ok(driven.quit)
    }

    /// Run the shell `command` the user typed after `!`, as `bash` runs it
    /// for the model; nothing joins the conversation of the agent. Returns
    /// whether the user or a signal asked to quit.
    async fn shell(&mut self, ui: &mut Ui, command: &str) -> Result<bool, Error> {
        ui.app.start_prompt(&format!("!{command}"));
        let id = SHELL_CALL.to_owned();
        ui.app.apply(Update::ToolCall {
            id: id.clone(),
            name: BASH_TOOL.to_owned(),
            args: json!({ "command": command }),
        });
        let steering = self.agent.steering();
        let (tx, updates) = mpsc::unbounded_channel();
        let run = self.agent.run_command(command, |chunk| {
            let _ = tx.send(Update::ToolOutput(chunk.to_owned()));
        });
        let driven = ui.drive(&mut self.signals, &steering, updates, run).await?;
        let outcome = driven.outcome.map(|content| {
            ui.app.apply(Update::ToolResult {
                id,
                content,
                details: None,
            });
            Ok(())
        });
        ui.end(outcome, &steering);
        Ok(driven.quit)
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
