use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateThumbnail, CreateUnfurledMediaItem, CreateActionRow, CreateButton,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::ui::{self, card};
use crate::utils::interaction::{
    avatar_url, defer, edit_panel, member_avatar, reply_panel, user_option, user_option_id,
};
use crate::utils::images::load_avatar;

const COMPLIMENTS: &[&str] = &[
    "masz najlepszy śmiech na całym serwerze 🌸",
    "Twoja energia potrafi poprawić dzień każdemu ☀️",
    "jesteś tak sympatyczny(a), że aż chce się pisać na czacie 💬",
    "Twoje pomysły są zawsze świeże i kreatywne ✨",
    "masz w sobie coś, co sprawia, że ludzie czują się swobodnie 🤍",
    "jesteś mistrzem/mistrzynią dobrych vibes 🌈",
    "Twoja obecność to najlepsza część tego serwera 🫶",
    "potrafisz rozśmieszyć nawet w najgorszy dzień 😄",
    "masz świetny gust — w muzyce, grach i memach 🎧",
    "Twoja kreatywność zasługuje na własną galerię 🎨",
    "jesteś dobrym człowiekiem i to czuć 🍀",
    "Twoje komentarze to złoto 💛",
    "masz cudowną wyobraźnię 🌙",
    "jesteś jak ciepła kawa w deszczowy dzień ☕",
    "Twoja cierpliwość to supermoc 🦸",
    "potrafisz dostrzec dobro w innych 👀",
    "masz najpiękniejszy uśmiech na kawiarence 😊",
    "jesteś perełką tej społeczności 🐚",
    "Twoja pasja jest zaraźliwa 🔥",
    "świetnie się z Tobą rozmawia 🗨️",
    "jesteś niesamowicie pomocny(a) 💪",
    "masz w sobie mnóstwo ciepła 🧸",
    "Twoja szczerość jest na wagę złota ⚖️",
    "jesteś kimś, kogo dobrze mieć po swojej stronie 🤝",
];

const KISS_LINES: &[&str] = &[
    "posyła Ci buziaka w policzek 💋",
    "przytula Cię mocno i całuje w czoło 😘",
    "całuje Cię w rączkę, jak przystało na prawdziwą damę/dżentelmena 💕",
    "rzuca się na Ciebie z buziakiem! 😘",
    "całuje Cię tak, że aż motylki w brzuchu 🦋",
    "nieśmiało całuje Cię w policzek 😊",
    "zasypuje Cię buziakami! 💋💋💋",
    "całuje Cię w czubek głowy 😘",
    "przesyła Ci całusa przez ekran 💌",
    "całuje Cię i ucieka, zanim zdążysz zareagować 🏃‍♂️💨",
];

struct KomplementCommand;
struct KissCommand;
struct ShipCommand;

impl SlashCommand for KomplementCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("komplement")
            .description("Losowy komplement dla Ciebie lub kogoś")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Komu wysłać komplement?").required(false))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let local = command.member.as_deref();
            let target_user = user_option(command, "osoba");
            let target_id = user_option_id(command, "osoba");
            let is_target = target_user.is_some();
            let subject_name = if let Some(user) = &target_user {
                user.display_name().to_string()
            } else if let Some(member) = local {
                member.display_name().to_string()
            } else {
                command.user.display_name().to_string()
            };
            let subject_avatar = if let Some(user) = &target_user {
                avatar_url(user)
            } else if let Some(member) = local {
                member_avatar(member)
            } else {
                avatar_url(&command.user)
            };
            let compliment = COMPLIMENTS[rand::random_range(0..COMPLIMENTS.len())];
            let giver_id = command.member.as_ref().map(|m| m.user.id).unwrap_or(command.user.id);
            let subtitle = if is_target {
                format!("`💐`〡Komplement dla <@{subject_id}>", subject_id = target_id.unwrap_or(command.user.id))
            } else {
                "`💐`〡Komplement dla Ciebie".to_string()
            };
            let text = if is_target {
                format!("`💐`〡{compliment}")
            } else {
                format!("`💐`〡<@{giver_id}>, wiesz, że {compliment}")
            };
            let panel = ui::brand("Komplement")
                .section(&subject_avatar, format!("## {subject_name}\n{subtitle}"))
                .text(text)
                .footer();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

impl SlashCommand for KissCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("buziak")
            .description("Wyślij buziaka wybranej osobie")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba", "Kogo całujesz?").required(true))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(member) = command.member.as_deref() else { return };
            let Some(target_user) = user_option(command, "osoba") else {
                reply_panel(ctx, command, ui::error("Nie znaleziono użytkownika").text("Upewnij się, że ta osoba jest na serwerze.").footer(), true).await;
                return;
            };
            if target_user.bot() {
                reply_panel(ctx, command, ui::warn("Boty są nieśmiałe 🌸").text("Spróbuj obdarzyć buziakiem człowieka!").footer(), true).await;
                return;
            }
            let self_kiss = target_user.id == member.user.id;
            let line = KISS_LINES[rand::random_range(0..KISS_LINES.len())];
            let title = if self_kiss {
                "Sam miłość!".to_string()
            } else {
                format!("{} → {}", member.display_name(), target_user.display_name())
            };
            let subtitle = if self_kiss {
                "`💋`〡Lustereczko, powiedz przecie...".to_string()
            } else {
                format!("`💋`〡Buziak dla <@{}>", target_user.id)
            };
            let text = if self_kiss {
                format!("`💋`〡<@{}> próbuje pocałować siebie... i całuje lustro 😘", member.user.id)
            } else {
                format!("`💋`〡<@{}> {line} <@{}>", member.user.id, target_user.id)
            };
            let panel = ui::brand("Pocałunek")
                .header(member_avatar(member), title, Some(&subtitle))
                .text(text)
                .footer();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

impl SlashCommand for ShipCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("dopasowanie")
            .description("Sprawdź, jak bardzo dwie osoby do siebie pasują")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba1", "Pierwsza osoba (puste = Ty, a druga będzie losowa)").required(false))
            .add_option(CreateCommandOption::new(CommandOptionType::User, "osoba2", "Druga osoba (puste = Ty)").required(false))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(self_member) = command.member.as_deref() else { return };
            let opt_a = user_option(command, "osoba1");
            let opt_b = user_option(command, "osoba2");
            let self_user = self_member.user.clone();
            let (user_a, user_b) = match (&opt_a, &opt_b) {
                (None, None) => {
                    let random = command.guild_id.and_then(|gid| {
                        ctx.cache.guild(gid).and_then(|guild| {
                            let candidates: Vec<_> = guild.members.iter().filter(|m| !m.user.bot() && m.user.id != self_user.id).cloned().collect();
                            if candidates.is_empty() { None } else { Some(candidates[rand::random_range(0..candidates.len())].user.clone()) }
                        })
                    });
                    let other = random.unwrap_or_else(|| self_user.clone());
                    (self_user.clone(), other)
                }
                (None, Some(b)) => (self_user.clone(), b.clone()),
                (Some(a), None) => (a.clone(), self_user.clone()),
                (Some(a), Some(b)) => (a.clone(), b.clone()),
            };
            let names_a = vec![user_a.display_name().to_string(), user_a.name.to_string()];
            let names_b = vec![user_b.display_name().to_string(), user_b.name.to_string()];
            let percent = if crate::utils::ship::is_special_pair(&names_a, &names_b) {
                crate::utils::ship::SPECIAL_PERCENT
            } else {
                crate::utils::ship::random_percent()
            };
            let ship_name = crate::utils::ship::ship_name(user_a.display_name(), user_b.display_name());
            let match_text = if percent > 100 {
                format!("**{percent}%** - przeznaczenie!")
            } else {
                format!("**{percent}%**")
            };
            defer(ctx, command, false).await;
            let url_a = avatar_url(&user_a);
            let url_b = avatar_url(&user_b);
            let (avatar_a, avatar_b) = tokio::join!(
                load_avatar(&url_a),
                load_avatar(&url_b)
            );
            let png = crate::utils::runtime::render(move || {
                card::render_ship(&names_a[0], &names_b[0], percent, avatar_a.as_ref(), avatar_b.as_ref())
            })
            .await;
            let panel = if let Some(png) = png {
                ui::brand("Ship")
                    .header(
                        avatar_url(&user_a),
                        format!("{} x {}", user_a.display_name(), user_b.display_name()),
                        Some(&format!("`💞`〡Szansa: {match_text}")),
                    )
                    .gallery_bytes("ship.png", png)
                    .field("`💞`〡Dopasowanie", &match_text)
                    .field("`🏷️`〡Imię pary", &ship_name)
                    .field("`👥`〡Osoby", format!("<@{}> x <@{}>", user_a.id, user_b.id))
                    .footer()
            } else {
                ui::error("Nie udało się wygenerować karty").text("Spróbuj ponownie za chwilę.").footer()
            };
            edit_panel(ctx, command, panel).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(KomplementCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(KissCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ShipCommand) }
}

#[allow(dead_code)]
fn _unused(_: CreateThumbnail<'static>, _: CreateUnfurledMediaItem<'static>, _: CreateActionRow<'static>, _: CreateButton<'static>) {}
