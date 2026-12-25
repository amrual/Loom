use std::time::Duration;
use zbus::{
    blocking::{Connection, connection::Builder},
    zvariant::OwnedValue,
};

pub(super) const PATIENCE: Duration = Duration::from_secs(3);

pub(super) fn session() -> zbus::Result<Connection> {
    limited(Builder::session()?)
}

pub(super) fn property(connection: &Connection, service: &str, path: &str, interface: &str, name: &str) -> zbus::Result<OwnedValue> {
    connection.call_method(Some(service), path, Some("org.freedesktop.DBus.Properties"), "Get", &(interface, name))?.body().deserialize()
}

fn limited(builder: Builder<'_>) -> zbus::Result<Connection> {
    builder.method_timeout(PATIENCE).build()
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
    };

    pub struct Running(pub Child);

    impl Running {
        pub fn signal(&self, signal: &str) {
            assert!(Command::new("kill").args([signal, &self.0.id().to_string()]).status().unwrap().success());
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub fn daemon() -> (Running, String) {
        let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        (Running(daemon), address.trim().to_owned())
    }

    pub fn client(address: &str) -> Connection {
        limited(Builder::address(address).unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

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
        let (_daemon, address) = testing::daemon();
        let service = Builder::address(address.as_str()).unwrap().serve_at(PATH, Silent).unwrap().build().unwrap();
        let client = testing::client(&address);
        let name = service.unique_name().unwrap().to_string();
        let (send, answer) = mpsc::channel();
        thread::spawn(move || send.send(client.call_method(Some(name.as_str()), PATH, Some(INTERFACE), "Wait", &()).is_err()));
        assert_eq!(answer.recv_timeout(PATIENCE * 3), Ok(true));
    }
}
