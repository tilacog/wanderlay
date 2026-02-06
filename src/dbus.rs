use crate::Command;

struct OverlayInterface {
    sender: async_channel::Sender<Command>,
}

#[zbus::interface(name = "org.wanderlay.Control")]
impl OverlayInterface {
    async fn toggle(&self) {
        let _ = self.sender.send(Command::Toggle).await;
    }
    async fn show(&self) {
        let _ = self.sender.send(Command::Show).await;
    }
    async fn hide(&self) {
        let _ = self.sender.send(Command::Hide).await;
    }
}

pub fn start(sender: async_channel::Sender<Command>) {
    std::thread::spawn(move || {
        let interface = OverlayInterface { sender };

        let conn = match zbus::blocking::connection::Builder::session()
            .and_then(|b| b.name("org.wanderlay.Control"))
            .and_then(|b| b.serve_at("/org/wanderlay/Control", interface))
            .and_then(zbus::blocking::connection::Builder::build)
        {
            Ok(c) => c,
            Err(e) => {
                eprintln!("wanderlay: D-Bus service unavailable: {e}");
                eprintln!(
                    "wanderlay: is another instance already running? \
                     Overlay will work but D-Bus control is disabled."
                );
                return;
            }
        };

        // Keep the connection alive by blocking this thread forever.
        let _conn = conn;
        loop {
            std::thread::park();
        }
    });
}
