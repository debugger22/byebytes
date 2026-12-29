//! Notifications with buttons, on each system.

use crate::Event;
use std::sync::{OnceLock, mpsc::Sender};

static SEND: OnceLock<Sender<Event>> = OnceLock::new();

/// Say where answers go. Call this once, on the main thread, before showing anything.
pub fn prepare(send: &Sender<Event>) {
    let _ = SEND.set(send.clone());
    system::prepare();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Clean,
    /// "Look inside", or a click on the notification itself.
    Look,
    Dismiss,
}

impl Answer {
    pub fn name(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Look => "look",
            Self::Dismiss => "dismiss",
        }
    }
}

pub struct Note<'a> {
    /// The answer comes back with this number.
    pub alert: Option<i64>,
    pub title: &'a str,
    pub body: &'a str,
    /// Such as "Clean 31 GB".
    pub clean: Option<&'a str>,
    /// There is a window to look inside.
    pub look: bool,
}

const LOOK: &str = "Look inside";

pub fn show(note: Note<'_>) {
    system::show(note);
}

fn answer(alert: Option<i64>, answer: Answer) {
    if let Some(send) = SEND.get() {
        let _ = send.send(Event::Answer { alert, answer });
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Answer, LOOK, Note};

    pub fn prepare() {}

    pub fn show(from: Note<'_>) {
        let mut note = notify_rust::Notification::new();
        note.appname("Byebytes").summary(from.title).body(from.body).icon("dev.byebytes.app");
        if let Some(clean) = from.clean {
            note.action("clean", clean);
        }
        if from.look {
            // "default" is a click on the notification itself.
            note.action("default", LOOK).action("look", LOOK);
        }
        let alert = from.alert;
        // Waiting for the answer blocks, so it gets its own thread. Without a desktop this fails,
        // and there is nobody to tell anyway.
        std::thread::spawn(move || {
            if let Ok(shown) = note.show() {
                shown.wait_for_action(|action| {
                    super::answer(
                        alert,
                        match action {
                            "clean" => Answer::Clean,
                            "look" | "default" => Answer::Look,
                            _ => Answer::Dismiss,
                        },
                    );
                });
            }
        });
    }
}

#[cfg(windows)]
mod system {
    use super::{Answer, LOOK, Note};
    use std::process::Command;
    use tauri_winrt_notification::{Toast, ToastDismissalReason};

    const NAME: &str = "dev.byebytes.agent";

    /// Windows shows notifications only from programs it knows by name.
    pub fn prepare() {
        use std::os::windows::process::CommandExt;
        let key = format!(r"HKCU\Software\Classes\AppUserModelId\{NAME}");
        let _ = Command::new("reg").args(["add", &key, "/v", "DisplayName", "/d", "Byebytes", "/f"]).creation_flags(0x0800_0000).output();
    }

    pub fn show(note: Note<'_>) {
        let mut toast = Toast::new(NAME).title(note.title).text1(note.body);
        if let Some(clean) = note.clean {
            toast = toast.add_button(clean, "clean");
        }
        if note.look && note.clean.is_some() {
            toast = toast.add_button(LOOK, "look");
        }
        let alert = note.alert;
        let toast = toast
            .on_activated(move |action| {
                super::answer(alert, if action.as_deref() == Some("clean") { Answer::Clean } else { Answer::Look });
                Ok(())
            })
            .on_dismissed(move |why| {
                // One that only timed out is still in the list, and can be answered later.
                if matches!(why, Some(ToastDismissalReason::UserCanceled)) {
                    super::answer(alert, Answer::Dismiss);
                }
                Ok(())
            });
        let _ = toast.show();
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod system {
    use super::{Answer, LOOK, Note};
    use block2::{DynBlock, RcBlock};
    use objc2::{
        AnyThread, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_foundation::{NSArray, NSBundle, NSError, NSSet, NSString, ns_string};
    use objc2_user_notifications::*;

    define_class!(
        // SAFETY: NSObject has no rules for its subclasses, and this one has nothing to clean up.
        #[unsafe(super(NSObject))]
        #[name = "ByebytesNotifications"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _: &UNUserNotificationCenter, _: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
                let id = response.notification().request().identifier().to_string();
                let alert = id.strip_prefix("alert-").and_then(|n| n.parse().ok());
                let action = response.actionIdentifier().to_string();
                super::answer(
                    alert,
                    match action.as_str() {
                        "clean" => Answer::Clean,
                        // Anything else but dismissing it is a click on the notification itself.
                        other if other.ends_with("DismissActionIdentifier") => Answer::Dismiss,
                        _ => Answer::Look,
                    },
                );
                done.call(());
            }
        }
    );

    /// Outside an app, asking macOS about notifications ends the program at once.
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        NSBundle::mainBundle().bundleIdentifier()?;
        NSBundle::mainBundle().bundlePath().to_string().ends_with(".app").then(UNUserNotificationCenter::currentNotificationCenter)
    }

    pub fn prepare() {
        let Some(center) = center() else { return };
        // SAFETY: `init` of NSObject takes nothing.
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center does not keep it alive, and it is needed until the program ends.
        std::mem::forget(delegate);
    }

    pub fn show(note: Note<'_>) {
        let Some(center) = center() else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(note.title));
        content.setBody(&NSString::from_str(note.body));
        if let Some(clean) = note.clean {
            let button = |id: &NSString, text: &str| {
                UNNotificationAction::actionWithIdentifier_title_options(id, &NSString::from_str(text), UNNotificationActionOptions::empty())
            };
            let mut buttons = vec![button(ns_string!("clean"), clean)];
            if note.look {
                buttons.push(button(ns_string!("look"), LOOK));
            }
            // Dismissing it counts as an answer too.
            let kind = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                ns_string!("offer"),
                &NSArray::from_retained_slice(&buttons),
                &NSArray::new(),
                UNNotificationCategoryOptions::CustomDismissAction,
            );
            center.setNotificationCategories(&NSSet::from_retained_slice(&[kind]));
            content.setCategoryIdentifier(ns_string!("offer"));
        }
        let id = note.alert.map_or_else(|| "result".to_owned(), |a| format!("alert-{a}"));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&id), &content, None);
        // The first time, macOS asks whether Byebytes may show notifications.
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
        let post = center.clone();
        center.requestAuthorizationWithOptions_completionHandler(
            options,
            &RcBlock::new(move |allowed: Bool, _: *mut NSError| {
                if allowed.as_bool() {
                    post.addNotificationRequest_withCompletionHandler(&request, None);
                }
            }),
        );
    }
}
