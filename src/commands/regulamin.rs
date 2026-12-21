use serenity::all::{
    ButtonStyle, CommandInteraction, ComponentInteraction, Context, CreateCommand,
    GenericChannelId, GuildId, RoleId,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::state::state;
use crate::ui::{self, Assets, button};
use crate::utils::interaction::{
    component_reply_panel, defer, edit_panel, is_admin, reply_panel, send_panel_to_channel,
};

const ACCEPT_ID: &str = "accept_rules";

async fn guild_icon_or_avatar(ctx: &Context, guild_id: GuildId) -> String {
    if let Some(icon) = ctx
        .http
        .get_guild(guild_id)
        .await
        .ok()
        .and_then(|guild| guild.icon_url())
    {
        return icon;
    }
    if let Ok(user) = ctx.http.get_current_user().await {
        return user
            .avatar_url()
            .unwrap_or_else(|| user.default_avatar_url());
    }
    "https://cdn.discordapp.com/embed/avatars/0.png".to_string()
}

pub async fn publish(
    ctx: &Context,
    guild_id: GuildId,
    destination: GenericChannelId,
) -> Result<(), String> {
    let icon_url = guild_icon_or_avatar(ctx, guild_id).await;

    // ---------- Wiadomość 1: wstęp + 01-06 ----------
    let part1 = ui::brand("Regulamin serwera")
        .banner("banner.png", Assets::banner())
        .section(
            icon_url,
            concat!(
                "## `🌸` Regulamin Silly Kawiarenki\n",
                "`🤹`〡Witaj na serwerze **Silly Kawiarenka**!\n",
                "Poznawaj nowe osoby, graj razem i rozmawiaj o anime, mandze i innych zainteresowaniach.\n",
                "-# Aby każdemu było tu miło, przestrzegaj poniższych zasad."
            ),
        )
        .separator()
        .field(
            "`🤝`〡01. Szacunek wobec innych",
            concat!(
                "- Traktuj wszystkich z szacunkiem, niezależnie od poglądów i zainteresowań.\n",
                "- Zabronione są obrażanie, nękanie, dyskryminacja, groźby oraz celowe prowokowanie konfliktów.\n",
                "- Żarty i przekomarzanie się są okej, o ile nie naruszają granic innych osób."
            ),
        )
        .field(
            "`📢`〡02. Spam i reklama",
            concat!(
                "- Zabronione jest nadmierne wysyłanie wiadomości, emoji, GIF-ów oraz nieuzasadnione oznaczanie użytkowników.\n",
                "- Reklama serwerów, profili, produktów lub usług wymaga zgody administracji.\n",
                "- Zakaz obejmuje też niechciane wiadomości prywatne do członków społeczności."
            ),
        )
        .field(
            "`🚫`〡03. Niedozwolone treści",
            concat!(
                "- Zabronione są treści pornograficzne, drastyczne, propagujące przemoc lub łamiące zasady Discorda.\n",
                "- Zakaz obejmuje wiadomości, załączniki, awatary, nazwy użytkowników i inne widoczne treści.\n",
                "- Nie publikuj materiałów mających szokować, obrażać lub wywoływać dyskomfort."
            ),
        )
        .field(
            "`🫣`〡04. Spoilery",
            concat!(
                "- Istotne wydarzenia z anime, mang, gier, filmów i seriali oznaczaj odpowiednio.\n",
                "- Używaj formatowania Discorda: `||spoiler||`.\n",
                "- Nie umieszczaj spoilerów w nazwach kanałów, wiadomościach powitalnych ani miejscach, gdzie nie da się ich ukryć."
            ),
        )
        .field(
            "`🗂️`〡05. Porządek na kanałach",
            concat!(
                "- Korzystaj z kanałów zgodnie z ich przeznaczeniem.\n",
                "- Unikaj publikowania tych samych wiadomości na wielu kanałach.\n",
                "- Stosuj się do dodatkowych zasad obowiązujących na poszczególnych kanałach."
            ),
        )
        .field(
            "`🎙️`〡06. Kanały głosowe",
            concat!(
                "- Szanuj komfort pozostałych uczestników rozmowy.\n",
                "- Zabronione jest zakłócanie rozmów, krzyczenie, odtwarzanie uciążliwych dźwięków i nadużywanie mikrofonu.\n",
                "- Nagrywanie i udostępnianie rozmów wymaga zgody ich uczestników."
            ),
        );

    // ---------- Wiadomość 2: 07-12 + przycisk ----------
    let part2 = ui::brand("Regulamin — ciąg dalszy")
        .field(
            "`🔒`〡07. Prywatność i bezpieczeństwo",
            concat!(
                "- Zabronione jest udostępnianie cudzych danych osobowych, prywatnych wiadomości, zdjęć i nagrań bez zgody zainteresowanych.\n",
                "- Nie rozpowszechniaj szkodliwych plików, podejrzanych linków ani treści służących oszustwom.\n",
                "- Podszywanie się pod użytkowników lub administrację jest zabronione."
            ),
        )
        .field(
            "`🎮`〡08. Wspólna rozgrywka",
            concat!(
                "- Szanuj innych podczas wspólnego grania.\n",
                "- Zabronione jest celowe utrudnianie rozgrywki, nękanie współgraczy i wywoływanie konfliktów.\n",
                "- Rywalizacja i żarty są dozwolone, o ile nie naruszają pozostałych zasad."
            ),
        )
        .field(
            "`🛡️`〡09. Administracja i moderacja",
            concat!(
                "- Stosuj się do poleceń administracji związanych z utrzymaniem porządku.\n",
                "- Decyzje można wyjaśniać w kontakcie prywatnym lub na wyznaczonym kanale.\n",
                "- Zabronione jest obchodzenie nałożonych kar i utrudnianie pracy administracji."
            ),
        )
        .field(
            "`💬`〡10. Zasady platformy Discord",
            concat!(
                "- Obowiązują [Warunki korzystania z Discorda](https://discord.com/terms) oraz [Wytyczne dla społeczności](https://discord.com/guidelines).\n",
                "- Naruszenie zasad platformy może skutkować karą na serwerze, niezależnie od reszty regulaminu."
            ),
        )
        .separator()
        .field(
            "`⚖️`〡11. System kar",
            concat!(
                "**Ostrzeżenie**\n",
                "-# Upomnienie za naruszenie regulaminu.\n\n",
                "**Wyciszenie**\n",
                "-# Czasowe ograniczenie możliwości komunikacji.\n\n",
                "**Wyrzucenie**\n",
                "-# Usunięcie z serwera z możliwością ponownego dołączenia.\n\n",
                "**Ban czasowy**\n",
                "-# Zablokowanie dostępu na określony czas.\n\n",
                "**Ban permanentny**\n",
                "-# Bezterminowe zablokowanie dostępu.\n\n",
                "-# Administracja dobiera karę do charakteru naruszenia. Przy poważnych naruszeniach może ją nałożyć bez ostrzeżenia."
            ),
        )
        .field(
            "`📌`〡12. Postanowienia końcowe",
            concat!(
                "- Dołączenie do społeczności oznacza obowiązek przestrzegania regulaminu.\n",
                "- Administracja może aktualizować regulamin, a o istotnych zmianach poinformuje na serwerze.\n",
                "- Sytuacje nieopisane w regulaminie rozpatrujemy indywidualnie, z myślą o bezpieczeństwie i dobru społeczności."
            ),
        )
        .separator()
        .field(
            "`♾️`〡Na koniec",
            concat!(
                "**Silly Kawiarenka** to przede wszystkim miejsce do wspólnego spędzania czasu. 🌸\n",
                "Szanuj innych, zachowuj zdrowy rozsądek i pomagaj tworzyć społeczność, do której chce się wracać.\n\n",
                "-# Kliknięcie przycisku poniżej oznacza akceptację regulaminu i odblokowuje pozostałe kanały."
            ),
        )
        .buttons(vec![button(
            ACCEPT_ID,
            "🌸〡Akceptuję regulamin",
            ButtonStyle::Success,
        )])
        .footer();

    send_panel_to_channel(ctx, destination, part1)
        .await
        .map_err(|_| {
            "Nie udało się wysłać regulaminu. Sprawdź uprawnienia bota na tym kanale.".to_string()
        })?;
    send_panel_to_channel(ctx, destination, part2)
        .await
        .map_err(|_| "Nie udało się wysłać drugiej części regulaminu.".to_string())?;
    Ok(())
}

struct RegulaminCommand;

impl SlashCommand for RegulaminCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("regulamin")
            .description("Opublikuj regulamin z przyciskiem akceptacji (Admin)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            if command.member.is_none() {
                return;
            }
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień."), true).await;
                return;
            }
            defer(ctx, command, true).await;
            match publish(ctx, guild_id, command.channel_id).await {
                Ok(()) => {
                    edit_panel(
                        ctx,
                        command,
                        ui::success("Panel regulaminu został opublikowany."),
                    )
                    .await;
                }
                Err(message) => {
                    edit_panel(ctx, command, ui::error(message)).await;
                }
            }
        })
    }
}

struct AcceptRulesButton;

impl ButtonHandler for AcceptRulesButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != ACCEPT_ID {
                return;
            }
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            let Some(member) = interaction.member.as_deref() else {
                return;
            };
            let user_id = member.user.id;
            let settings = state().settings();
            let role_id = settings
                .verify_role
                .trim()
                .parse::<u64>()
                .ok()
                .map(RoleId::new);
            let Some(role_id) = role_id else {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Rola weryfikacji nie istnieje")
                        .text("Ustaw poprawne `bot.verify-role` w konfiguracji."),
                    true,
                )
                .await;
                return;
            };
            let role_exists = guild_id
                .roles(&ctx.http)
                .await
                .map(|roles| roles.get(&role_id).is_some())
                .unwrap_or(false);
            if !role_exists {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Rola weryfikacji nie istnieje")
                        .text("Ustaw poprawne `bot.verify-role` w konfiguracji."),
                    true,
                )
                .await;
                return;
            }
            if member.roles.contains(&role_id) {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::warn("Regulamin jest już zaakceptowany."),
                    true,
                )
                .await;
                return;
            }
            match ctx
                .http
                .add_member_role(guild_id, user_id, role_id, None)
                .await
            {
                Ok(()) => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::success("Regulamin zaakceptowany").text(
                            "Dostęp do serwera został odblokowany. Miłej zabawy!",
                        ),
                        true,
                    )
                    .await;
                }
                Err(err) => {
                    tracing::error!("[Regulamin] {err}");
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::error("Nie udało się nadać roli").text(
                            "Bot nie ma uprawnień do zarządzania rolą weryfikacji.",
                        ),
                        true,
                    )
                    .await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(RegulaminCommand),
    }
}

inventory::submit! {
    ButtonRegistration {
        key: ACCEPT_ID,
        create: || Box::new(AcceptRulesButton),
    }
}
