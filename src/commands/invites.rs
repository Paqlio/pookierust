use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    GuildId, Member, RoleId, UserId,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::models::InviteEntry;
use crate::state::state;
use crate::ui;
use crate::utils::interaction::{
    integer_option, is_admin, member_avatar, reply_panel, user_option,
};

fn parse_role(value: &str) -> Option<RoleId> {
    value.trim().parse::<u64>().ok().map(RoleId::new)
}

async fn fetch_member(ctx: &Context, guild_id: GuildId, user_id: UserId) -> Option<Member> {
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(member) = guild.members.get(&user_id) {
            return Some(member.clone());
        }
    ctx.http.get_member(guild_id, user_id).await.ok()
}

async fn apply_reward(
    ctx: &Context,
    guild_id: GuildId,
    inviter_id: UserId,
    total: i32,
) {
    let settings = state().settings_shared();
    let threshold = settings.invite_reward_threshold.max(1);
    if settings.invite_reward_role.trim().is_empty() || total < threshold {
        return;
    }
    let Some(role_id) = parse_role(&settings.invite_reward_role) else {
        return;
    };
    let Some(member) = fetch_member(ctx, guild_id, inviter_id).await else {
        return;
    };
    if member.roles.contains(&role_id) {
        return;
    }
    if let Err(err) = guild_id
        .add_member_role(&ctx.http, inviter_id, role_id, None)
        .await
    {
        tracing::error!("[Invites] Nie udało się nadać roli nagrody: {err}");
    }
}

fn stats_for(user_id: &str) -> InviteEntry {
    state()
        .invites
        .read(|store| store.users.get(user_id).cloned().unwrap_or_default())
}

fn rank_for(user_id: &str) -> usize {
    let my_total = {
        let entry = stats_for(user_id);
        entry.regular + entry.bonus
    };
    let better = state().invites.read(|store| {
        store
            .users
            .iter()
            .filter(|(id, entry)| id.as_str() != user_id && entry.regular + entry.bonus > my_total)
            .count()
    });
    better + 1
}

pub struct InvitesCommand;

impl SlashCommand for InvitesCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("invites")
            .description("Pokazuje statystyki zaproszeń użytkownika")
            .add_option(CreateCommandOption::new(
                CommandOptionType::User,
                "uzytkownik",
                "Użytkownik (domyślnie Ty)",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                let panel = ui::error("Brak serwera")
                    .text("Ta komenda działa tylko na serwerze.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let target_member: Option<Member> = if let Some(user) = user_option(command, "uzytkownik") {
                fetch_member(ctx, guild_id, user.id).await
            } else {
                command.member.as_deref().cloned()
            };
            let Some(target) = target_member else {
                let panel = ui::error("Nie znaleziono użytkownika")
                    .text("Upewnij się, że ta osoba jest na serwerze.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            if target.user.bot() {
                let panel = ui::warn("Boty nie mają zaproszeń.").footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let target_id = target.user.id.to_string();
            let entry = stats_for(&target_id);
            let total = entry.regular + entry.bonus;
            let rank = rank_for(&target_id);
            let settings = state().settings_shared();
            let threshold = settings.invite_reward_threshold.max(1);
            let remaining = if total >= threshold { 0 } else { threshold - total };
            let reward_text = if remaining == 0 {
                format!("nagroda przyznana (próg {threshold})")
            } else {
                format!("jeszcze **{remaining}** (próg {threshold})")
            };
            let panel = ui::brand("Zaproszenia")
                .header(
                    member_avatar(&target),
                    target.display_name(),
                    Some("`📨`〡Statystyki zaproszeń"),
                )
                .field("`📊`〡Łącznie", format!("**{total}**"))
                .field("`📥`〡Regularne", format!("**{}**", entry.regular))
                .field("`📤`〡Wyszły", format!("**{}**", entry.leaves))
                .field("`🎁`〡Bonusowe", format!("**{}**", entry.bonus))
                .field("`🏆`〡Miejsce", format!("#{rank}"))
                .field("`🎯`〡Do nagrody", reward_text)
                .footer();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

pub struct InviteTopCommand;

impl SlashCommand for InviteTopCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("invitetop").description("Ranking zapraszających (Top 10)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut entries: Vec<(String, InviteEntry)> = state().invites.read(|store| {
                store
                    .users
                    .iter()
                    .map(|(id, entry)| (id.clone(), entry.clone()))
                    .collect()
            });
            entries.sort_by(|a, b| {
                let a_total = a.1.regular + a.1.bonus;
                let b_total = b.1.regular + b.1.bonus;
                b_total.cmp(&a_total).then_with(|| a.0.cmp(&b.0))
            });
            entries.truncate(10);
            if entries.is_empty() {
                let panel = ui::warn("Ranking zaproszeń jest pusty")
                    .text("Nikt jeszcze nikogo nie zaprosił.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let icon_url = command
                .guild_id
                .and_then(|guild_id| ctx.cache.guild(guild_id))
                .and_then(|guild| guild.icon_url());
            let icon_url = icon_url.unwrap_or_else(|| {
                let me = ctx.cache.current_user();
                me.avatar_url().unwrap_or_else(|| me.default_avatar_url())
            });
            let mut panel = ui::brand("Ranking zaproszeń").header(
                icon_url,
                "Top 10 zapraszających",
                Some("`📨`〡Najwięcej zaproszonych osób"),
            );
            let medals = ["🥇", "🥈", "🥉"];
            for (index, (id, entry)) in entries.iter().enumerate() {
                let total = entry.regular + entry.bonus;
                let icon = if index < medals.len() {
                    medals[index].to_string()
                } else {
                    format!("`#{:02}`", index + 1)
                };
                panel = panel.field(
                    format!("{icon}〡<@{id}>"),
                    format!("**{total}** zaproszeń (`{}` regularnych)", entry.regular),
                );
            }
            reply_panel(ctx, command, panel.footer(), false).await;
        })
    }
}

pub struct AddInvitesCommand;

impl SlashCommand for AddInvitesCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("dodajzaproszenia")
            .description("Dodaje bonusowe zaproszenia użytkownikowi (administrator)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik")
                    .required(true),
            )
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "ilosc",
                    "Liczba bonusowych zaproszeń",
                )
                .required(true)
                .min_int_value(1)
                .max_int_value(10000),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                let panel = ui::error("Brak uprawnień.").footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let Some(guild_id) = command.guild_id else {
                let panel = ui::error("Brak serwera")
                    .text("Ta komenda działa tylko na serwerze.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let Some(user) = user_option(command, "osoba") else {
                let panel = ui::error("Nie znaleziono użytkownika.").footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let Some(amount) = integer_option(command, "ilosc") else {
                return;
            };
            if fetch_member(ctx, guild_id, user.id).await.is_none() {
                let panel = ui::error("Nie znaleziono użytkownika.").footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let amount = amount.clamp(1, 10000) as i32;
            let target_id = user.id.to_string();
            let total = state().invites.write(|store| {
                let entry = store.users.entry(target_id).or_default();
                entry.bonus = entry.bonus.saturating_add(amount);
                entry.regular + entry.bonus
            });
            state().invites.save();
            let ctx_clone = ctx.clone();
            let user_id = user.id;
            tokio::spawn(async move {
                apply_reward(&ctx_clone, guild_id, user_id, total).await;
            });
            let panel = ui::success("Dodano bonusowe zaproszenia")
                .field("`👤`〡Użytkownik", format!("<@{}>", user.id))
                .field("`➕`〡Dodano", format!("**{amount}**"))
                .field("`📊`〡Łącznie", format!("**{total}**"))
                .footer();
            reply_panel(ctx, command, panel, true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(InvitesCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(InviteTopCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(AddInvitesCommand) as Box<dyn SlashCommand>,
    }
}
