use std::time::Duration;
use zbus::blocking::{Connection, connection::Builder};

const PATIENCE: Duration = Duration::from_secs(3);

pub(super) fn session() -> zbus::Result<Connection> {
    limited(Builder::session()?)
}

fn limited(builder: Builder<'_>) -> zbus::Result<Connection> {
    builder.method_timeout(PATIENCE).build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::mpsc,
        thread,
    };

    const PATH: &str = "/org/loom/Silent";
    const INTERFACE: &str = "org.loom.Silent";

    struct Silent;

    #[zbus::interface(name = "org.loom.Silent")]
    impl Silent {
        async fn wait(&self) {
            std::future::pending::<()>().await
        }
    }

    #[test]
    fn a_call_to_a_service_that_never_answers_ends() {
        let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let service = Builder::address(address.trim()).unwrap().serve_at(PATH, Silent).unwrap().build().unwrap();
        let client = limited(Builder::address(address.trim()).unwrap()).unwrap();
        let name = service.unique_name().unwrap().to_string();
        let (send, answer) = mpsc::channel();
        thread::spawn(move || send.send(client.call_method(Some(name.as_str()), PATH, Some(INTERFACE), "Wait", &()).is_err()));
        let failed = answer.recv_timeout(PATIENCE * 3);
        daemon.kill().unwrap();
        daemon.wait().unwrap();
        assert_eq!(failed, Ok(true));
    }
}
