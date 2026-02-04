use std::sync::mpsc::Sender;
use std::sync::Mutex;

use crate::Command;

struct OverlayInterface {
    sender: Mutex<Sender<Command>>,
}

#[zbus::interface(name = "org.wanderlay.Overlay")]
impl OverlayInterface {
    async fn toggle(&self) {
        let _ = self.sender.lock().unwrap().send(Command::Toggle);
    }
    async fn show(&self) {
        let _ = self.sender.lock().unwrap().send(Command::Show);
    }
    async fn hide(&self) {
        let _ = self.sender.lock().unwrap().send(Command::Hide);
    }
}

pub fn start(sender: Sender<Command>) {
    std::thread::spawn(move || {
        let interface = OverlayInterface {
            sender: Mutex::new(sender),
        };

        let _conn = zbus::blocking::connection::Builder::session()
            .expect("failed to connect to session bus")
            .name("org.wanderlay.Overlay")
            .expect("failed to register bus name")
            .serve_at("/org/wanderlay/Overlay", interface)
            .expect("failed to serve D-Bus interface")
            .build()
            .expect("failed to build D-Bus connection");

        // Keep the connection alive forever
        loop {
            std::thread::park();
        }
    });
}
