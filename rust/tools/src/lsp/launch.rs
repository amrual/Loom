use super::{
    server::{Host, Server},
    stream,
};
use crate::{
    arguments::{Arguments, OPTIONS},
    runner::strings,
};
use std::io;

pub struct Launch {
    arguments: Vec<String>,
}

impl Launch {
    pub fn new(arguments: &[String]) -> Self {
        Self {
            arguments: arguments.to_vec(),
        }
    }

    pub fn run(&self) -> u8 {
        self.serve(io::stdin(), io::stdout().lock())
    }

    pub fn serve(&self, input: impl io::Read + Send + 'static, output: impl io::Write) -> u8 {
        match self.server() {
            Ok(server) => stream::serve(input, output, server).unwrap_or(1),
            Err(error) => {
                eprintln!("{error}");
                2
            }
        }
    }

    fn server(&self) -> Result<Server, String> {
        let parsed = Arguments::parse("lsp", &self.arguments, OPTIONS, &["--stdio"])?;
        parsed.require("lsp", 0..=0)?;
        let mut host = Host::default();
        let config = parsed.environment_from(|_, raw| host.manifests.push(raw.clone()))?;
        if config.profile.as_ref().is_none_or(|p| p.theme_directory.is_none()) {
            host.theme = config.standalone_theme();
        }
        if let Some(profile) = config.profile {
            host.name = profile.name;
            host.module_paths = profile.module_paths;
            host.hints = profile.completion.unwrap_or_default();
            host.prelude_docs = profile.prelude_docs.unwrap_or_default();
        }
        if let Some((path, source)) = config.prelude {
            host.prelude = Some(source);
            host.prelude_path = path;
        }
        if let Some(root) = config.root
            && host.name == "Telegram"
        {
            host.strings = strings::telegram(&root);
        }
        Ok(Server::new(config.env, host))
    }
}
