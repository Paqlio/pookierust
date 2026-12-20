mod commands;

use std::env;
use serenity::all::{
    Command, Context, Ready, EventHandler, GatewayIntents,
    Interaction, CreateInteractionResponse,
    CreateInteractionResponseMessage,
};
use serenity::{async_trait, Client};

struct Handler;

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        println!("Logged in as {}", ready.user.name);
        println!("Registering commands...");

        match Command::set_global_commands(
            &ctx.http,
            vec![
                commands::test::register(),
            ],
        )
            .await
        {
            Ok(commands) => {
                println!("Registered {} commands", commands.len());

                for command in commands {
                    println!("Registered command: /{}", command.name);
                }
            }
            Err(why) => {
                eprintln!("Failed to register commands: {why:?}");
            }
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction {
            println!("Executing command: /{}", command.data.name);

            let content = match command.data.name.as_str() {
                "ping" => commands::test::run(),
                _ => return,
            };

            let response = CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(content),
            );

            if let Err(why) = command.create_response(&ctx.http, response).await {
                eprintln!("Command error: {why:?}");
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let token = env::var("DISCORD_TOKEN")
        .expect("Expected a token in the environment");

    let intents =
        GatewayIntents::GUILDS
            | GatewayIntents::GUILD_MESSAGES
            | GatewayIntents::DIRECT_MESSAGES
            | GatewayIntents::MESSAGE_CONTENT;

    let mut client = Client::builder(&token, intents)
        .event_handler(Handler)
        .await
        .expect("Err creating client");

    if let Err(why) = client.start().await {
        eprintln!("Client error: {why:?}");
    }
}