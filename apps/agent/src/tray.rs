//! The icon in the menu bar or tray, and its menu.

use crate::{Event, View};
use std::sync::mpsc::Sender;

const LOOK: &str = "Look again now";
const QUIT: &str = "Quit Byebytes";

/// The icon, as red, green, blue and opacity.
fn icon() -> Result<(Vec<u8>, u32, u32), String> {
    let file = std::io::Cursor::new(include_bytes!("../../../assets/icons/tray@2x.png"));
    let mut reader = png::Decoder::new(file).read_info().map_err(|e| e.to_string())?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("the icon is too large")?];
    let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    data.truncate(info.buffer_size());
    Ok((data, info.width, info.height))
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Event, LOOK, QUIT, Sender, View, icon};
    use ksni::{MenuItem, blocking::TrayMethods, menu::StandardItem};

    struct Tray {
        view: View,
        send: Sender<Event>,
        icon: ksni::Icon,
    }

    impl ksni::Tray for Tray {
        // The menu is all there is, so a click opens it too.
        const MENU_ON_ACTIVATE: bool = true;

        fn id(&self) -> String {
            "byebytes".into()
        }

        fn title(&self) -> String {
            "Byebytes".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let text = |label: &str| MenuItem::from(StandardItem { label: label.into(), enabled: false, ..Default::default() });
            let button = |label: &str, press: fn(&mut Self, Option<String>)| {
                MenuItem::from(StandardItem { label: label.into(), activate: Box::new(press), ..Default::default() })
            };
            let mut menu = vec![text(&self.view.free)];
            if let Some(offer) = &self.view.offer {
                menu.push(button(offer, |t, _| drop(t.send.send(Event::Clean))));
            }
            menu.extend([MenuItem::Separator, text(&self.view.next), button(LOOK, |t, _| drop(t.send.send(Event::Scan))), MenuItem::Separator]);
            menu.push(button(QUIT, |_, _| std::process::exit(0)));
            menu
        }
    }

    pub fn run(send: Sender<Event>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
        let (mut data, width, height) = icon()?;
        // This desktop standard wants opacity first.
        data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.rotate_right(1));
        let tray = Tray { view: View::default(), send, icon: ksni::Icon { width: width as i32, height: height as i32, data } };
        // Some desktops, such as plain GNOME, have no tray, and a server has no desktop at all. The
        // agent works without one.
        let handle = tray.assume_sni_available(true).spawn().ok();
        work(Box::new(move |view| {
            if let Some(handle) = &handle {
                handle.update(|t| t.view = view);
            }
        }));
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::{Event, LOOK, QUIT, Sender, View, icon};
    use tao::{
        event::{Event as Happened, StartCause},
        event_loop::{ControlFlow, EventLoopBuilder},
    };
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    enum Message {
        Show(View),
        Pressed(MenuEvent),
    }

    struct Parts {
        _tray: TrayIcon,
        menu: Menu,
        free: MenuItem,
        offer: MenuItem,
        offer_shown: bool,
        next: MenuItem,
    }

    impl Parts {
        fn new() -> Result<Self, String> {
            let (data, width, height) = icon()?;
            let icon = Icon::from_rgba(data, width, height).map_err(|e| e.to_string())?;
            let (free, next) = (MenuItem::with_id("free", "Byebytes", false, None), MenuItem::with_id("next", "Starting", false, None));
            let offer = MenuItem::with_id("clean", "Clean", true, None);
            let menu = Menu::new();
            let look = MenuItem::with_id("look", LOOK, true, None);
            let quit = MenuItem::with_id("quit", QUIT, true, None);
            menu.append_items(&[&free, &PredefinedMenuItem::separator(), &next, &look, &PredefinedMenuItem::separator(), &quit]).map_err(|e| e.to_string())?;
            let builder = TrayIconBuilder::new().with_tooltip("Byebytes").with_menu(Box::new(menu.clone()));
            // Only macOS recolours a one-colour icon to suit the menu bar.
            #[cfg(target_os = "macos")]
            let builder = builder.with_icon_templated(icon);
            #[cfg(not(target_os = "macos"))]
            let builder = builder.with_icon(icon);
            let tray = builder.build().map_err(|e| e.to_string())?;
            Ok(Self { _tray: tray, menu, free, offer, offer_shown: false, next })
        }

        fn show(&mut self, view: &View) {
            self.free.set_text(&view.free);
            self.next.set_text(&view.next);
            if let Some(text) = &view.offer {
                self.offer.set_text(text);
            }
            if view.offer.is_some() != self.offer_shown {
                let changed = if view.offer.is_some() { self.menu.insert(&self.offer, 1) } else { self.menu.remove(&self.offer) };
                self.offer_shown = if changed.is_ok() { view.offer.is_some() } else { self.offer_shown };
            }
        }
    }

    pub fn run(send: Sender<Event>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
        #[allow(unused_mut)]
        let mut events = EventLoopBuilder::<Message>::with_user_event().build();
        #[cfg(target_os = "macos")]
        {
            use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
            events.set_activation_policy(ActivationPolicy::Accessory);
        }
        let (show, pressed) = (events.create_proxy(), events.create_proxy());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e| drop(pressed.send_event(Message::Pressed(e))))));
        let mut work = Some(work);
        let mut parts = None;
        events.run(move |event, _, flow| {
            *flow = ControlFlow::Wait;
            match event {
                Happened::NewEvents(StartCause::Init) => {
                    // Without an icon it still watches the disk.
                    parts = Parts::new().inspect_err(|e| eprintln!("byebytes-agent: no icon: {e}")).ok();
                    if let Some(work) = work.take() {
                        let show = show.clone();
                        std::thread::spawn(move || work(Box::new(move |view| drop(show.send_event(Message::Show(view))))));
                    }
                }
                Happened::UserEvent(Message::Show(view)) => {
                    if let Some(parts) = &mut parts {
                        parts.show(&view);
                    }
                }
                Happened::UserEvent(Message::Pressed(e)) => match e.id.as_ref() {
                    "clean" => drop(send.send(Event::Clean)),
                    "look" => drop(send.send(Event::Scan)),
                    "quit" => std::process::exit(0),
                    _ => {}
                },
                _ => {}
            }
        })
    }
}

/// Show the icon and run `work` beside it. Only comes back if the icon cannot even be read.
pub fn run(send: Sender<Event>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
    system::run(send, work)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_is_readable() {
        let (data, width, height) = super::icon().unwrap();
        assert_eq!(data.len(), (width * height * 4) as usize);
    }
}
