use serenity::all::CreateCommand;

pub fn register() -> CreateCommand {
    CreateCommand::new("ping")
        .description("Ping")
}

pub fn run() -> String {
    "Pong!".to_string()
}