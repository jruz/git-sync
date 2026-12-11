use crate::{core::check, utils::output::Output};

#[tracing::instrument]
pub async fn run() -> Output {
    match check::run().await {
        Ok(()) => Output {
            success: true,
            text: "git-sync.toml is valid\n".to_owned(),
        },
        Err(error) => Output {
            success: false,
            text: format!("configuration invalid: {error}\n"),
        },
    }
}
