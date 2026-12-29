//! Notifications with one button, on each system.

use crate::Event;
use std::sync::{OnceLock, mpsc::Sender};

static SEND: OnceLock<Sender<Event>> = OnceLock::new();

/// Say where answers go. Call this once, on the main thread, before showing anything.
pub fn prepare(send: &Sender<Event>) {
    let _ = SEND.set(send.clone());
    system::prepare();
}

/// Show a notification. With an `alert` number, the answer comes back as an event.
pub fn show(alert: Option<i64>, title: &str, body: &str, button: Option<&str>) {
    system::show(alert, title, body, button);
}

fn answer(alert: i64, clean: bool) {
    if let Some(send) = SEND.get() {
        let _ = send.send(Event::Answer { alert, clean });
    }
}

#[cfg(target_os = "linux")]
mod system {
    pub fn prepare() {}

    pub fn show(alert: Option<i64>, title: &str, body: &str, button: Option<&str>) {
        let mut note = notify_rust::Notification::new();
        note.appname("Byebytes").summary(title).body(body).icon("byebytes");
        if let Some(button) = button {
            note.action("clean", button);
        }
        // Waiting for the answer blocks, so it gets its own thread. Without a desktop this fails,
        // and there is nobody to tell anyway.
        std::thread::spawn(move || {
            if let (Ok(shown), Some(alert)) = (note.show(), alert) {
                shown.wait_for_action(|action| super::answer(alert, action == "clean"));
            }
        });
    }
}

#[cfg(windows)]
mod system {
    use std::process::Command;
    use tauri_winrt_notification::{Toast, ToastDismissalReason};

    const NAME: &str = "dev.byebytes.agent";

    /// Windows shows notifications only from programs it knows by name.
    pub fn prepare() {
        use std::os::windows::process::CommandExt;
        let key = format!(r"HKCU\Software\Classes\AppUserModelId\{NAME}");
        let _ = Command::new("reg").args(["add", &key, "/v", "DisplayName", "/d", "Byebytes", "/f"]).creation_flags(0x0800_0000).output();
    }

    pub fn show(alert: Option<i64>, title: &str, body: &str, button: Option<&str>) {
        let mut toast = Toast::new(NAME).title(title).text1(body);
        if let Some(button) = button {
            toast = toast.add_button(button, "clean");
        }
        if let Some(alert) = alert {
            toast = toast
                .on_activated(move |action| {
                    super::answer(alert, action.as_deref() == Some("clean"));
                    Ok(())
                })
                .on_dismissed(move |why| {
                    // One that only timed out is still in the list, and can be answered later.
                    if matches!(why, Some(ToastDismissalReason::UserCanceled)) {
                        super::answer(alert, false);
                    }
                    Ok(())
                });
        }
        let _ = toast.show();
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod system {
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
                if let Some(alert) = id.strip_prefix("alert-").and_then(|n| n.parse().ok()) {
                    super::answer(alert, response.actionIdentifier().to_string() == "clean");
                }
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

    pub fn show(alert: Option<i64>, title: &str, body: &str, button: Option<&str>) {
        let Some(center) = center() else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        if let Some(button) = button {
            let clean = UNNotificationAction::actionWithIdentifier_title_options(
                ns_string!("clean"),
                &NSString::from_str(button),
                UNNotificationActionOptions::empty(),
            );
            // Dismissing it counts as an answer too.
            let kind = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                ns_string!("offer"),
                &NSArray::from_retained_slice(&[clean]),
                &NSArray::new(),
                UNNotificationCategoryOptions::CustomDismissAction,
            );
            center.setNotificationCategories(&NSSet::from_retained_slice(&[kind]));
            content.setCategoryIdentifier(ns_string!("offer"));
        }
        let id = alert.map_or_else(|| "result".to_owned(), |a| format!("alert-{a}"));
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
