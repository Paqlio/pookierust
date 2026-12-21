use std::future::Future;
use std::pin::Pin;

use serenity::all::{
    CommandInteraction, ComponentInteraction, Context, CreateCommand, FullEvent, ModalInteraction,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait SlashCommand: Send + Sync {
    fn build(&self) -> CreateCommand<'static>;
    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()>;
}

pub struct CommandRegistration {
    pub create: fn() -> Box<dyn SlashCommand>,
}

inventory::collect!(CommandRegistration);

pub trait ButtonHandler: Send + Sync {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()>;
}

pub struct ButtonRegistration {
    pub key: &'static str,
    pub create: fn() -> Box<dyn ButtonHandler>,
}

inventory::collect!(ButtonRegistration);

pub trait SelectHandler: Send + Sync {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()>;
}

pub struct SelectRegistration {
    pub key: &'static str,
    pub create: fn() -> Box<dyn SelectHandler>,
}

inventory::collect!(SelectRegistration);

pub trait ModalHandler: Send + Sync {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ModalInteraction,
    ) -> BoxFuture<'a, ()>;
}

pub struct ModalRegistration {
    pub key: &'static str,
    pub create: fn() -> Box<dyn ModalHandler>,
}

inventory::collect!(ModalRegistration);

pub trait AutocompleteHandler: Send + Sync {
    fn handle<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction)
    -> BoxFuture<'a, ()>;
}

pub struct AutocompleteRegistration {
    pub name: &'static str,
    pub create: fn() -> Box<dyn AutocompleteHandler>,
}

inventory::collect!(AutocompleteRegistration);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    Ready,
    Message,
    MessageUpdate,
    MessageDelete,
    MessageDeleteBulk,
    ReactionAdd,
    ReactionRemove,
    VoiceStateUpdate,
    GuildMemberAddition,
    GuildMemberRemoval,
    GuildMemberUpdate,
    InviteCreate,
    InviteDelete,
    InteractionCreate,
    Other,
}

pub const ALL_EVENT_KINDS: &[EventKind] = &[
    EventKind::Ready,
    EventKind::Message,
    EventKind::MessageUpdate,
    EventKind::MessageDelete,
    EventKind::MessageDeleteBulk,
    EventKind::ReactionAdd,
    EventKind::ReactionRemove,
    EventKind::VoiceStateUpdate,
    EventKind::GuildMemberAddition,
    EventKind::GuildMemberRemoval,
    EventKind::GuildMemberUpdate,
    EventKind::InviteCreate,
    EventKind::InviteDelete,
    EventKind::InteractionCreate,
    EventKind::Other,
];

pub fn event_kind(event: &FullEvent) -> EventKind {
    match event {
        FullEvent::Ready { .. } => EventKind::Ready,
        FullEvent::Message { .. } => EventKind::Message,
        FullEvent::MessageUpdate { .. } => EventKind::MessageUpdate,
        FullEvent::MessageDelete { .. } => EventKind::MessageDelete,
        FullEvent::MessageDeleteBulk { .. } => EventKind::MessageDeleteBulk,
        FullEvent::ReactionAdd { .. } => EventKind::ReactionAdd,
        FullEvent::ReactionRemove { .. } => EventKind::ReactionRemove,
        FullEvent::VoiceStateUpdate { .. } => EventKind::VoiceStateUpdate,
        FullEvent::GuildMemberAddition { .. } => EventKind::GuildMemberAddition,
        FullEvent::GuildMemberRemoval { .. } => EventKind::GuildMemberRemoval,
        FullEvent::GuildMemberUpdate { .. } => EventKind::GuildMemberUpdate,
        FullEvent::InviteCreate { .. } => EventKind::InviteCreate,
        FullEvent::InviteDelete { .. } => EventKind::InviteDelete,
        FullEvent::InteractionCreate { .. } => EventKind::InteractionCreate,
        _ => EventKind::Other,
    }
}

pub trait EventHandler: Send + Sync {
    fn events(&self) -> &'static [EventKind] {
        ALL_EVENT_KINDS
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()>;
}

pub struct EventRegistration {
    pub create: fn() -> Box<dyn EventHandler>,
}

inventory::collect!(EventRegistration);

pub trait BotModule: Send + Sync {
    fn name(&self) -> &'static str;
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }
    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>>;
    fn stop<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn save<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn restartable(&self) -> bool {
        false
    }
}

pub struct ModuleRegistration {
    pub create: fn() -> Box<dyn BotModule>,
}

inventory::collect!(ModuleRegistration);
