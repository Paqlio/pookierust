use std::time::Duration;

use serenity::all::{
    CommandInteraction, Context, CreateCommand, CreateComponent, CreateMessage, MessageFlags,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::storage::questions::Question;
use crate::ui;
use crate::utils::interaction::{defer, edit_panel, is_admin, reply_panel};

struct QuestionCommand;

impl SlashCommand for QuestionCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("pytanie").description("Opublikuj pytanie dnia poza harmonogramem (Admin)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnien.").footer(), true).await;
                return;
            }
            defer(ctx, command, true).await;
            match publish_random(ctx, true).await {
                Ok(channel_id) => {
                    let panel = ui::success("Pytanie wyslane")
                        .text(format!("Opublikowano na kanale <#{channel_id}>."))
                        .footer();
                    edit_panel(ctx, command, panel).await;
                }
                Err(err) => {
                    let panel = ui::error("Nie udalo sie wyslac pytania").text(err).footer();
                    edit_panel(ctx, command, panel).await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(QuestionCommand) }
}

pub async fn publish_random(ctx: &Context, scheduled: bool) -> Result<String, String> {
    let state = crate::state::state();
    let settings = crate::config_shared();
    let ping_role = settings.question_role.clone();
    let (channel_id, question) = {
        
        state.questions.read(|q| {
            let active: Vec<Question> = q
                .questions
                .iter()
                .filter(|item| item.active && !item.text.trim().is_empty())
                .cloned()
                .collect();
            if active.is_empty() {
                return None;
            }
            let qsettings = q.settings.clone();
            let index = rand::random_range(0..active.len());
            let chosen = active[index].clone();
            let channel = if qsettings.channel_id.trim().is_empty() {
                settings.question_channel.clone()
            } else {
                qsettings.channel_id.clone()
            };
            Some((channel, chosen))
        })
    }
    .ok_or_else(|| "Brak aktywnej puli pytan.".to_string())?;
    if channel_id.trim().is_empty() {
        return Err("Nie ustawiono kanalu pytania dnia.".into());
    }
    let Ok(channel_id_num) = channel_id.parse::<u64>() else {
        return Err("Nieprawidlowy kanal pytania dnia.".into());
    };
    let channel = serenity::all::GenericChannelId::new(channel_id_num);
    let mut panel = ui::brand("Pytanie dnia!")
        .banner("banner.png", crate::ui::assets::banner())
        .section_with_description(
            "attachment://icon.png",
            "Ikona Pookie-chan",
            format!("## Pytanie na dziś!\n{}", question.text),
        )
        .separator()
        .field(
            "Dołącz do rozmowy",
            format!(
                "Podziel się swoją odpowiedzią na czacie!\n-# Nowe pytanie codziennie o {:02}:{:02}",
                settings.question_hour.max(0),
                settings.question_minute.max(0)
            ),
        );
    if !question.category.trim().is_empty() {
        panel = panel.text(format!("`🏷️`〡Kategoria: **{}**", question.category));
    }
    if !ping_role.trim().is_empty() {
        panel = panel.text(format!("<@&{ping_role}>"));
    }
    let mut panel = panel
        .footer()
        .add_file_bytes("icon.png", crate::ui::assets::icon());
    let files = panel.take_files();
    let message = CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(panel.into_container())])
        .files(files);
    let sent = channel
        .send_message(&ctx.http, message)
        .await
        .map_err(|err| format!("Nie udalo sie wyslac pytania: {err}"))?;
    let now = chrono::Local::now();
    state.questions.write(|data| {
        if scheduled {
            data.settings.last_published_date = now.format("%Y-%m-%d").to_string();
        }
        data.settings.last_published_id = question.id.clone();
        data.settings.last_published_at = now.timestamp();
        data.settings.last_message_id = sent.id.get().to_string();
        data.deck_ids.retain(|id| id != &question.id);
        if let Some(item) = data.questions.iter_mut().find(|q| q.id == question.id) {
            item.last_used_at = now.timestamp();
            item.updated_at = now.timestamp();
        }
        data.publications.insert(
            0,
            crate::storage::questions::QuestionPublication {
                question_id: question.id.clone(),
                question_text: question.text.clone(),
                message_id: sent.id.get().to_string(),
                channel_id: channel_id.clone(),
                at: now.timestamp(),
                scheduled,
            },
        );
        data.publications.truncate(100);
    });
    state.questions.save();
    Ok(channel_id)
}

pub async fn scheduler_tick() {
    let state = crate::state::state();
    let settings = crate::config_shared();
    let now = chrono::Local::now();
    if now.hour() != settings.question_hour as u32 || now.minute() != settings.question_minute as u32 {
        return;
    }
    let today = now.format("%Y-%m-%d").to_string();
    let already = state.questions.read(|data| {
        data.settings.enabled && data.settings.last_published_date == today
    });
    if already {
        return;
    }
    if let Some(ctx) = crate::runtime::context() {
        let _ = ctx;
    }
    let _ = Duration::from_secs(1);
}

use chrono::Timelike;
