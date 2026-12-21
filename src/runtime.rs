use std::sync::OnceLock;

use serenity::all::Context;

static CONTEXT: OnceLock<Context> = OnceLock::new();

pub fn set_context(ctx: Context) {
    let _ = CONTEXT.set(ctx);
}

pub fn context() -> Option<&'static Context> {
    CONTEXT.get()
}
