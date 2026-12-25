// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The agent the user talks with: the prompts, the shell commands typed
//! after `!`, and the slash commands.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::PathBuf;

use genai::adapter::AdapterKind;
use genai::chat::{ChatMessage, ChatRole};
use mh_cli::{PromptSaver, PromptStats, Session, Signals, short_id};
use mh_core::tools::BASH_TOOL;
use mh_core::{Agent, Command, Error, ModelInfo, Thinking};
use serde_json::json;
use tokio::sync::mpsc;

use crate::app::StatusInfo;
use crate::model::Conversation;
use crate::picker::Picker;
use crate::slash::{self, SlashCommand};
use crate::undo::{ChangeKind, Files, Undo, UndoPlan};
use crate::update::Update;
use crate::{Ui, clipboard};

/// The id of the call that shows a command of the user.
const SHELL_CALL: &str = "shell";

/// What the commands that need a session tell without one.
const NO_SESSIONS: &str = "sessions are off (--no-session)";

/// The answer that confirms `/undo`.
const UNDO: &str = "Undo";

/// The agent the user talks with, and what its prompts need.
pub struct Chat {
    pub agent: Agent,
    pub session: Option<Session>,
    pub commands: Vec<Command>,
    pub signals: Signals,
    /// The providers whose models the user may pick.
    pub adapters: Vec<AdapterKind>,
    /// Their models, asked for once.
    pub models: Option<Vec<ModelInfo>>,
    /// The files of the project as they were before the last prompts.
    pub files: Option<Files>,
    /// What `/undo` does once the user confirms it.
    pub undo_asked: Option<UndoPlan>,
}

impl Chat {
    /// Run the prompt `text` while the screen stays live, and save it.
    /// Returns whether the user or a signal asked to quit.
    pub async fn prompt(&mut self, ui: &mut Ui, text: &str) -> Result<bool, Error> {
        self.checkpoint().await;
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
        saved(
            ui,
            saver.finish(agent.history(), stats.usage, stats.context),
        );
        let outcome = driven
            .outcome
            .map(|res| res.map(drop).map_err(|e| e.to_string()));
        ui.end(outcome, &steering);
        self.sync_checkpoints().await;
        Ok(driven.quit)
    }

    /// Run the shell `command` the user typed after `!`, as `bash` runs it
    /// for the model; nothing joins the conversation of the agent. Returns
    /// whether the user or a signal asked to quit.
    pub async fn shell(&mut self, ui: &mut Ui, command: &str) -> Result<bool, Error> {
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

    /// Run the slash `command`. Returns whether the user or a signal asked
    /// to quit.
    pub async fn slash(&mut self, ui: &mut Ui, command: SlashCommand) -> Result<bool, Error> {
        match command {
            SlashCommand::Quit => return Ok(true),
            SlashCommand::Help => ui.app.notice(&slash::help_text()),
            SlashCommand::Status => self.status(ui),
            SlashCommand::Model(Some(name)) => self.set_model(ui, &name).await,
            SlashCommand::Model(None) => return self.pick_model(ui).await,
            SlashCommand::Thinking(level) => self.thinking(ui, level.as_deref()),
            SlashCommand::Resume(Some(id)) => self.resume(ui, &id).await,
            SlashCommand::Resume(None) => self.pick_session(ui),
            SlashCommand::New => self.new_session(ui),
            SlashCommand::Fork => self.fork(ui),
            SlashCommand::Compact(focus) => return self.compact(ui, focus.as_deref()).await,
            SlashCommand::Retry => return self.retry(ui).await,
            SlashCommand::Undo => self.ask_undo(ui).await,
            SlashCommand::Copy => self.copy(ui),
            SlashCommand::Export(path) => self.export(ui, path),
            SlashCommand::Remember(text) => self.remember(ui, text.as_deref().unwrap_or_default()),
        }
        Ok(false)
    }

    fn status(&self, ui: &mut Ui) {
        let StatusInfo {
            model,
            thinking,
            context,
            usage,
            ..
        } = ui.app.status();
        let session = self.session.as_ref().map_or("not saved", Session::short_id);
        let text = format!(
            "model: {model} · thinking: {thinking}\n\
             session: {session} · {} messages\n\
             context: {context} tokens · used: {} in, {} out, {} cached",
            self.agent.history().len(),
            usage.input,
            usage.output,
            usage.cached,
        );
        ui.app.notice(&text);
    }

    /// Use the model `name` from now on, saved in the session.
    async fn set_model(&mut self, ui: &mut Ui, name: &str) {
        if name != self.agent.model() {
            self.agent.set_model(name);
            ui.app.status_mut().model = name.to_owned();
            if let Some(session) = &mut self.session {
                saved(ui, session.record_model(name));
            }
        }
        ui.app.notice(&format!("model: {name}"));
        self.check_thinking(ui).await;
    }

    /// Ask which thinking efforts the model takes, and fall back to the
    /// default when it does not take the one in use.
    pub async fn check_thinking(&mut self, ui: &mut Ui) {
        let levels = self.agent.thinking_levels().await;
        let thinking = self.agent.thinking();
        if levels.as_ref().is_some_and(|l| !l.contains(&thinking)) {
            let model = self.agent.model();
            ui.app.notice(&format!(
                "{model} does not take thinking {thinking}: using default"
            ));
            self.set_thinking(ui, Thinking::Default);
        }
        ui.app.set_thinking_levels(levels);
    }

    /// Use the thinking effort `level` from now on, saved in the session.
    fn set_thinking(&mut self, ui: &mut Ui, level: Thinking) {
        self.agent.set_thinking(level);
        ui.app.status_mut().thinking = level;
        if let Some(session) = &mut self.session {
            saved(ui, session.record_thinking(level));
        }
    }

    /// Show the thinking effort, or use `level`.
    fn thinking(&mut self, ui: &mut Ui, level: Option<&str>) {
        let list = |levels: &[Thinking]| {
            let names: Vec<&str> = levels.iter().map(|l| l.as_str()).collect();
            names.join(", ")
        };
        let takes = ui.app.thinking_levels();
        let text = match level.map(str::parse::<Thinking>) {
            None => {
                let takes = takes.map(|l| format!(" (this model takes {})", list(l)));
                format!(
                    "thinking: {}{}",
                    self.agent.thinking(),
                    takes.unwrap_or_default()
                )
            }
            Some(Err(err)) => err,
            Some(Ok(level)) => match takes.filter(|l| !l.contains(&level)) {
                Some(levels) => format!(
                    "{} does not take thinking {level}; it takes {}",
                    self.agent.model(),
                    list(levels)
                ),
                None => {
                    self.set_thinking(ui, level);
                    format!("thinking: {level}")
                }
            },
        };
        ui.app.notice(&text);
    }

    /// Let the user pick a model of the providers set up, asking them
    /// once. Returns whether the user or a signal asked to quit meanwhile.
    async fn pick_model(&mut self, ui: &mut Ui) -> Result<bool, Error> {
        if self.adapters.is_empty() {
            ui.app.notice(&format!(
                "model: {}\nno provider is set up: set the API key of one, or add it to ~/.mh/auth.toml",
                self.agent.model()
            ));
            return Ok(false);
        }
        if self.models.is_none() {
            ui.app.start_work();
            let steering = self.agent.steering();
            let list = self.agent.list_models(&self.adapters);
            let updates = mpsc::unbounded_channel().1;
            let driven = ui
                .drive(&mut self.signals, &steering, updates, list)
                .await?;
            ui.end(driven.outcome.as_ref().map(|_| Ok(())), &steering);
            let Some(list) = driven.outcome.filter(|_| !driven.quit) else {
                return Ok(driven.quit);
            };
            for (provider, err) in list.errors {
                ui.app
                    .notice(&format!("could not list the models of {provider}: {err}"));
            }
            self.models = Some(list.models).filter(|models| !models.is_empty());
        }
        match &self.models {
            Some(models) => ui.app.pick(Picker::models(models, self.agent.model())),
            None => ui.app.notice("the providers listed no model"),
        }
        Ok(false)
    }

    /// Let the user pick a session of the folder to resume.
    fn pick_session(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else {
            return ui.app.notice(NO_SESSIONS);
        };
        match session.list() {
            Ok(list) if list.is_empty() => ui.app.notice("no session is saved for this folder"),
            Ok(list) => {
                let current = (!self.agent.history().is_empty()).then(|| session.current_id());
                ui.app.pick(Picker::sessions(list, current));
            }
            Err(err) => ui
                .app
                .notice(&format!("could not list the sessions: {err}")),
        }
    }

    /// Go on with the session `id`, with its own model and thinking effort.
    async fn resume(&mut self, ui: &mut Ui, id: &str) {
        let Some(session) = &mut self.session else {
            return ui.app.notice(NO_SESSIONS);
        };
        let data = match session.load(id) {
            Ok(data) => data,
            Err(err) => return ui.app.notice(&format!("could not resume: {err}")),
        };
        if data.meta.id == session.current_id() && !self.agent.history().is_empty() {
            return ui.app.notice("already in this session");
        }
        session.activate(&data);
        let model = data.meta.model.clone();
        // Sessions saved before it was recorded keep the one in use.
        let thinking = data.meta.thinking.unwrap_or(self.agent.thinking());
        let res = session.resume(&data, &model, thinking, false);
        let (usage, context) = (session.usage(), session.context());
        let mut conversation = Conversation::default();
        conversation.restore(&data.messages, &data.diffs, session.fork_point());
        ui.app.reset(conversation);
        saved(ui, res);
        // The files as they were before the prompts of another conversation.
        self.forget_checkpoints();
        *ui.app.status_mut() = StatusInfo {
            model: model.clone(),
            thinking,
            context,
            compact_at: self.agent.auto_compact(),
            usage,
        };
        let text = format!(
            "resumed session {} · {} messages",
            short_id(&data.meta.id),
            data.messages.len()
        );
        self.agent.set_model(model);
        self.agent.set_thinking(thinking);
        self.agent.set_history(data.messages);
        ui.app.notice(&text);
        self.check_thinking(ui).await;
    }

    fn new_session(&mut self, ui: &mut Ui) {
        self.agent.clear();
        if let Some(session) = &mut self.session {
            session.rotate(self.agent.model(), self.agent.thinking());
        }
        self.forget_checkpoints();
        ui.app.reset(Conversation::default());
        let status = ui.app.status_mut();
        status.usage = Default::default();
        status.context = 0;
        ui.app.notice("new session");
    }

    /// Go on in a copy of the session.
    fn fork(&mut self, ui: &mut Ui) {
        let Some(session) = &mut self.session else {
            return ui.app.notice(NO_SESSIONS);
        };
        if self.agent.history().is_empty() {
            return ui.app.notice("nothing to fork");
        }
        let from = session.current_id().to_owned();
        let agent = &self.agent;
        let text = match session.fork(agent.model(), agent.thinking(), agent.history()) {
            Ok(()) => {
                ui.app.fork(&from);
                let from = short_id(&from);
                format!(
                    "forked session {from}: now in {}, {from} stays as it was",
                    session.short_id()
                )
            }
            Err(err) => format!("could not fork: {err}"),
        };
        ui.app.notice(&text);
    }

    /// Sum up the conversation, with `focus` on what to keep. Returns
    /// whether the user or a signal asked to quit meanwhile.
    async fn compact(&mut self, ui: &mut Ui, focus: Option<&str>) -> Result<bool, Error> {
        let agent = &mut self.agent;
        let before = agent.history().len();
        if before == 0 {
            ui.app.notice("nothing to compact");
            return Ok(false);
        }
        ui.app.notice("compacting the conversation…");
        ui.app.start_work();
        let mut stats = PromptStats::default();
        let steering = agent.steering();
        let (tx, updates) = mpsc::unbounded_channel();
        let work = agent.compact(focus, |event| {
            stats.on_event(&event);
            // The summary takes the place of the conversation: not shown.
            let text = |u: &Update| {
                matches!(
                    u,
                    Update::ReasoningDelta(_) | Update::TextDelta(_) | Update::Text(_)
                )
            };
            if let Some(update) = Update::from_event(event).filter(|u| !text(u)) {
                let _ = tx.send(update);
            }
        });
        let driven = ui
            .drive(&mut self.signals, &steering, updates, work)
            .await?;
        let outcome = driven
            .outcome
            .map(|res| res.map(drop).map_err(|e| e.to_string()));
        if let Some(Ok(())) = outcome {
            ui.app.apply(Update::Compacted(before));
            if let Some(session) = &mut self.session {
                saved(
                    ui,
                    session.record_compact(self.agent.history(), stats.usage, 0),
                );
            }
        }
        ui.end(outcome, &steering);
        self.sync_checkpoints().await;
        Ok(driven.quit)
    }

    /// Send the last prompt again, without what it led to. Returns whether
    /// the user or a signal asked to quit meanwhile.
    async fn retry(&mut self, ui: &mut Ui) -> Result<bool, Error> {
        let Some(prompt) = self.agent.take_last_prompt() else {
            ui.app.notice("nothing to retry");
            return Ok(false);
        };
        if let Some(session) = &mut self.session {
            saved(ui, session.record_rewind(self.agent.history()));
        }
        ui.app.notice("sending the last prompt again");
        self.prompt(ui, &prompt).await
    }

    /// Copy the last text of the model to the clipboard.
    fn copy(&self, ui: &mut Ui) {
        let history = self.agent.history().iter().rev();
        let last = history
            .filter(|message| message.role == ChatRole::Assistant)
            .find_map(|message| message.content.joined_texts())
            .filter(|text| !text.trim().is_empty());
        let text = match last {
            None => "nothing to copy".to_owned(),
            Some(text) => match clipboard::copy(&text) {
                Ok(()) => format!(
                    "copied the last answer ({} characters)",
                    text.chars().count()
                ),
                Err(err) => format!("could not copy: {err}"),
            },
        };
        ui.app.notice(&text);
    }

    /// Write the conversation as Markdown to `path`, by default to a file
    /// of the working folder named after the session.
    fn export(&self, ui: &mut Ui, path: Option<String>) {
        let history = self.agent.history();
        if history.is_empty() {
            return ui.app.notice("nothing to export");
        }
        let path = path.map_or_else(
            || {
                let name = self
                    .session
                    .as_ref()
                    .map_or("conversation", Session::short_id);
                PathBuf::from(format!("mh-{name}.md"))
            },
            PathBuf::from,
        );
        let text = match mh_core::export::write_markdown(&path, history) {
            Ok(()) => format!("exported to {}", path.display()),
            Err(err) => format!("could not export to {}: {err}", path.display()),
        };
        ui.app.notice(&text);
    }

    /// Add the instruction `arg` to the `AGENTS.md` of the project, or to
    /// the one of the user when it starts with `--global`, and to this
    /// conversation.
    fn remember(&mut self, ui: &mut Ui, arg: &str) {
        let (global, text) = match arg.strip_prefix("--global") {
            Some(text) if text.is_empty() || text.starts_with(char::is_whitespace) => (true, text),
            _ => (false, arg),
        };
        if text.trim().is_empty() {
            return ui.app.notice("usage: /remember [--global] <text>");
        }
        let path = if global {
            // Only the user writes there: their symlink is followed.
            let path = mh_cli::config::agents_path();
            path.map(|path| std::fs::canonicalize(&path).unwrap_or(path))
        } else {
            let cwd = std::env::current_dir().ok();
            cwd.map(|cwd| mh_core::project_agents_file(&cwd))
        };
        let Some(path) = path else {
            return ui.app.notice("no folder to write AGENTS.md in");
        };
        let res = match path.parent() {
            Some(dir) if global => mh_core::private_file::create_dir(dir),
            _ => Ok(()),
        };
        let text = match res.and_then(|()| mh_core::remember(&path, text)) {
            Ok(line) => {
                self.agent.add_instruction(&line);
                format!("added to {}", path.display())
            }
            Err(err) => format!("could not add to {}: {err}", path.display()),
        };
        ui.app.notice(&text);
    }

    /// Remember the files as they are now, for `/undo` to go back to.
    async fn checkpoint(&self) {
        if let Some(files) = &self.files {
            let history = self.agent.history();
            files.checkpoint(history.len(), history_tag(history)).await;
        }
    }

    /// Forget the checkpoints of the files that are not of the
    /// conversation as it is now: the one of a prompt that left no
    /// message, as when it failed at once or is sent again, and all of
    /// them once the conversation was rewritten, as a compaction does.
    async fn sync_checkpoints(&self) {
        let Some(files) = &self.files else {
            return;
        };
        let history = self.agent.history();
        while let Some((messages, tag)) = files.last_checkpoint().await {
            let intact = messages <= history.len() && history_tag(&history[..messages]) == tag;
            if intact && messages < history.len() {
                return;
            }
            files.forget_checkpoints(!intact);
        }
    }

    /// Forget every checkpoint, as the conversation is another one.
    fn forget_checkpoints(&self) {
        if let Some(files) = &self.files {
            files.forget_checkpoints(true);
        }
    }

    /// What `/undo` would do in the conversation as it is now.
    async fn undo_plan(&self) -> Option<UndoPlan> {
        self.sync_checkpoints().await;
        self.files.as_ref()?.undo_plan().await
    }

    /// Show what `/undo` would do, and ask the user to confirm it.
    async fn ask_undo(&mut self, ui: &mut Ui) {
        let Some(plan) = self.undo_plan().await else {
            return ui.app.notice("nothing to undo");
        };
        let question = if plan.files.is_empty() && plan.kept.is_empty() {
            "The last prompt changed no file. Drop it from the conversation?"
        } else {
            let changed = plan.files.iter().map(|file| {
                let what = match file.kind {
                    ChangeKind::Added => "delete",
                    ChangeKind::Modified => "restore",
                    ChangeKind::Deleted => "create",
                };
                format!("  {what:<8}{}", file.path.display())
            });
            let kept = (plan.kept.iter())
                .map(|(path, reason)| format!("  keep    {} ({reason})", path.display()));
            let lines: Vec<String> = changed.chain(kept).collect();
            ui.app.notice(&format!(
                "Files changed since the last prompt was sent:\n{}",
                lines.join("\n")
            ));
            "Put these files back as they were, and drop the last prompt from the conversation?"
        };
        ui.app
            .ask(question, &[UNDO.to_owned(), "Cancel".to_owned()]);
        self.undo_asked = Some(plan);
    }

    /// Take `answer` to the question of the UI.
    pub async fn answer(&mut self, ui: &mut Ui, answer: &str) {
        match self.undo_asked.take() {
            Some(plan) if answer == UNDO => self.undo(ui, plan).await,
            Some(_) => ui.app.notice("undo cancelled"),
            None => {}
        }
    }

    /// The user closed the question of the UI.
    pub fn cancel(&mut self, ui: &mut Ui) {
        if self.undo_asked.take().is_some() {
            ui.app.notice("undo cancelled");
        }
    }

    /// Put the files back as they were before the last prompt, and drop
    /// the prompt and what it led to, if that is what the plan `shown`
    /// says. When the files changed since, the plan as it is now is shown
    /// and asked about again.
    async fn undo(&mut self, ui: &mut Ui, shown: UndoPlan) {
        // Looked up again: only a checkpoint of this conversation is used.
        let done = match (self.undo_plan().await, &self.files) {
            (Some(_), Some(files)) => files.undo(shown).await,
            _ => None,
        };
        let Undo { plan, failed } = match done {
            Some(Ok(undo)) => undo,
            Some(Err(_)) => {
                ui.app.notice("the files changed since: nothing was undone");
                return self.ask_undo(ui).await;
            }
            None => return ui.app.notice("nothing to undo"),
        };
        let mut history = self.agent.history().to_vec();
        history.truncate(plan.messages);
        self.agent.set_history(history);
        if let Some(session) = &mut self.session {
            saved(ui, session.record_rewind(self.agent.history()));
        }
        for (path, err) in &failed {
            ui.app
                .notice(&format!("could not put back {}: {err}", path.display()));
        }
        let files = plan.files.len() - failed.len();
        let unit = if files == 1 { "file" } else { "files" };
        ui.app.notice(&format!(
            "undone: {files} {unit} put back, the last prompt dropped"
        ));
    }
}

/// What tells the last of `messages`: a checkpoint of the files goes with
/// the conversation it was taken in, not with one as long.
fn history_tag(messages: &[ChatMessage]) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Some(last) = messages.last() {
        serde_json::to_string(last)
            .unwrap_or_default()
            .hash(&mut hasher);
    }
    hasher.finish()
}

/// Tell the user when saving the session failed with `res`.
fn saved(ui: &mut Ui, res: io::Result<()>) {
    if let Err(err) = res {
        ui.app
            .notice(&format!("warning: could not save session: {err}"));
    }
}
