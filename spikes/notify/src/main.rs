//! Phase 0: a macOS notification with buttons, from a small program without GPUI.
//! `check` only reads the permission, so it never shows a prompt. `send` asks for permission and posts one.
#[cfg(target_os = "macos")]
mod mac {
    use block2::{DynBlock, RcBlock};
    use objc2::{
        AnyThread, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_foundation::{NSArray, NSDate, NSError, NSRunLoop, NSSet, ns_string};
    use objc2_user_notifications::*;
    use std::{
        ptr::NonNull,
        sync::atomic::{AtomicBool, Ordering},
    };

    static DONE: AtomicBool = AtomicBool::new(false);

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "ByebytesNotifyDelegate"]
        struct Delegate;
        unsafe impl NSObjectProtocol for Delegate {}
        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _: &UNUserNotificationCenter,
                _: &UNNotification,
                done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                done.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                done: &DynBlock<dyn Fn()>,
            ) {
                println!("you chose: {}", response.actionIdentifier());
                done.call(());
                DONE.store(true, Ordering::SeqCst);
            }
        }
    );

    fn wait(seconds: u32) {
        for _ in 0..seconds * 10 {
            if DONE.swap(false, Ordering::SeqCst) {
                return;
            }
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.1));
        }
        println!("nothing happened within {seconds} seconds");
    }

    pub fn run(send: bool) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        center.getNotificationSettingsWithCompletionHandler(&RcBlock::new(
            |s: NonNull<UNNotificationSettings>| {
                let status = unsafe { s.as_ref() }.authorizationStatus();
                println!(
                    "permission: {}",
                    match status {
                        UNAuthorizationStatus::NotDetermined => "not asked yet",
                        UNAuthorizationStatus::Denied => "denied",
                        UNAuthorizationStatus::Authorized => "allowed",
                        _ => "other",
                    }
                );
                DONE.store(true, Ordering::SeqCst);
            },
        ));
        wait(5);
        if !send {
            return;
        }
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &RcBlock::new(|ok: Bool, error: *mut NSError| {
                println!("allowed: {}", ok.as_bool());
                if let Some(e) = unsafe { error.as_ref() } {
                    println!("error: {}", e.localizedDescription());
                }
                DONE.store(true, Ordering::SeqCst);
            }),
        );
        wait(60);
        let clean = UNNotificationAction::actionWithIdentifier_title_options(
            ns_string!("clean"),
            ns_string!("Clean 31 GB"),
            UNNotificationActionOptions::empty(),
        );
        let look = UNNotificationAction::actionWithIdentifier_title_options(
            ns_string!("look"),
            ns_string!("Look inside"),
            UNNotificationActionOptions::Foreground,
        );
        let kind = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            ns_string!("cleanup"),
            &NSArray::from_retained_slice(&[clean, look]),
            &NSArray::new(),
            UNNotificationCategoryOptions::empty(),
        );
        center.setNotificationCategories(&NSSet::from_retained_slice(&[kind]));
        let content = UNMutableNotificationContent::new();
        content.setTitle(ns_string!("31 GB of old build files can go"));
        content.setBody(ns_string!(
            "All of it rebuilds itself. This is a test: nothing will be removed."
        ));
        content.setCategoryIdentifier(ns_string!("cleanup"));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            ns_string!("test"),
            &content,
            None,
        );
        center.addNotificationRequest_withCompletionHandler(&request, None);
        println!("sent. Hover over it and pick a button.");
        wait(60);
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    mac::run(std::env::args().nth(1).as_deref() == Some("send"));
}
