//! Phase 0: a tray icon with no GPUI in the process. Clicking it starts the panel as its own program.
use std::{process::Command, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tao::{event::{Event, StartCause}, event_loop::{ControlFlow, EventLoopBuilder}};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

fn icon() -> Icon {
    let file = std::io::Cursor::new(include_bytes!("../../../assets/icons/tray@2x.png"));
    let mut reader = png::Decoder::new(file).read_info().expect("a valid icon");
    let mut data = vec![0; reader.output_buffer_size().expect("a known size")];
    let info = reader.next_frame(&mut data).expect("one frame");
    data.truncate(info.buffer_size());
    Icon::from_rgba(data, info.width, info.height).expect("an RGBA icon")
}

fn open_panel() {
    let panel = std::env::current_exe().unwrap().with_file_name(if cfg!(windows) { "spike-map.exe" } else { "spike-map" });
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    if let Err(e) = Command::new(panel).env("SPIKE_MODE", "panel").env("SPIKE_CLICKED", now.to_string()).spawn() {
        eprintln!("could not open the panel: {e}");
    }
}

fn main() {
    let seconds: u64 = std::env::var("AGENT_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
    let mut auto = std::env::var("AGENT_OPEN").is_ok();
    #[allow(unused_mut)]
    let mut events = EventLoopBuilder::<TrayIconEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        events.set_activation_policy(ActivationPolicy::Accessory);
    }
    let proxy = events.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |e| { let _ = proxy.send_event(e); }));
    let (start, mut tray) = (Instant::now(), None);
    events.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(start + Duration::from_secs(if auto { 1 } else { seconds }));
        match event {
            Event::NewEvents(StartCause::Init) => {
                let builder = TrayIconBuilder::new().with_tooltip("Byebytes test");
                // Only macOS recolours a one-colour icon to suit the menu bar.
                #[cfg(target_os = "macos")]
                let builder = builder.with_icon_templated(icon());
                #[cfg(not(target_os = "macos"))]
                let builder = builder.with_icon(icon());
                tray = Some(builder.build().expect("a tray icon"));
                println!("agent: tray icon shown {} ms after start", start.elapsed().as_millis());
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) if auto => { auto = false; open_panel(); }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => { tray.take(); *flow = ControlFlow::Exit; }
            Event::UserEvent(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) => open_panel(),
            _ => {}
        }
    });
}
