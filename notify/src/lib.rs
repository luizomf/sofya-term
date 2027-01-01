//! Notifications of macOS, and the clicks on them.
//!
//! macOS asks the user for permission when the first one comes. It only takes them from an app: without a bundle, as
//! when `sofya` runs from a build folder, nothing here does anything.
#![cfg(target_os = "macos")]

use std::sync::OnceLock;

use block2::{DynBlock, RcBlock};
use objc2::{
    AnyThread, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions as Options,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

type Tell = Box<dyn Fn(String) + Send + Sync>;

static TELL: OnceLock<Tell> = OnceLock::new();

/// Sets the handler of clicks. `tell` gets the sender of the notification.
pub fn when_clicked(tell: impl Fn(String) + Send + Sync + 'static) {
    static LISTENER: OnceLock<Retained<Listener>> = OnceLock::new();
    let Some(center) = center() else { return };
    if TELL.set(Box::new(tell)).is_ok() {
        // The center doesn't keep the listener alive.
        let listener = LISTENER.get_or_init(Listener::new);
        center.setDelegate(Some(ProtocolObject::from_ref(&**listener)));
    }
}

/// Shows a notification, in place of the last one of the same sender, with a sound if it's `loud`. The first time,
/// macOS asks its user first.
pub fn notify(sender: &str, title: &str, subtitle: &str, body: &str, loud: bool) {
    let Some(center) = center() else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setSubtitle(&NSString::from_str(subtitle));
    content.setBody(&NSString::from_str(body));
    content.setSound(loud.then(UNNotificationSound::defaultSound).as_deref());
    let sender = NSString::from_str(sender);
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&sender, &content, None);
    // If the user has answered before, this comes at once.
    let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
        if let Some(center) = self::center().filter(|_| granted.as_bool()) {
            center.addNotificationRequest_withCompletionHandler(&request, None);
        }
    });
    // The badge is the number on the app's icon: see `show_count` in `sofya-app`.
    let wanted = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge;
    center.requestAuthorizationWithOptions_completionHandler(wanted, &answered);
}

/// None without a bundle, since asking for it would then end the program.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "SofyaNotificationListener"]
    struct Listener;

    // SAFETY: it has no rules either.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: the methods have the types that the protocol gives them.
    unsafe impl UNUserNotificationCenterDelegate for Listener {
        /// Otherwise macOS shows nothing while the app is in front, whatever tab that shows.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _: &UNUserNotificationCenter, _: &UNNotification, show: &DynBlock<dyn Fn(Options)>) {
            show.call((Options::Banner | Options::List | Options::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(&self, _: &UNUserNotificationCenter, on: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            if let Some(tell) = TELL.get() {
                tell(on.notification().request().identifier().to_string());
            }
            done.call(());
        }
    }
);

impl Listener {
    fn new() -> Retained<Self> {
        // SAFETY: the initializer of NSObject.
        unsafe { msg_send![Self::alloc(), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests have no bundle, and neither has a build that is run by hand.
    #[test]
    fn without_an_app_nothing_happens() {
        assert!(center().is_none());
        when_clicked(|_| ());
        notify("main", "title", "", "body", true);
    }
}
