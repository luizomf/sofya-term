//! Notifications of macOS: what a program has to say to a user who is elsewhere, and the click on it.
//!
//! macOS asks the user for permission, once, when the first one comes. It takes them only from an
//! app: without a bundle, as when `sofya` runs from a build folder, nothing here does anything.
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

/// Sets the handler of clicks: `tell` hears who sent each notification that the user clicks on.
pub fn when_clicked(tell: impl Fn(String) + Send + Sync + 'static) {
    static LISTENER: OnceLock<Retained<Listener>> = OnceLock::new();
    let Some(center) = center() else { return };
    if TELL.set(Box::new(tell)).is_ok() {
        // The center doesn't keep it, so it stays here.
        let listener = LISTENER.get_or_init(Listener::new);
        center.setDelegate(Some(ProtocolObject::from_ref(&**listener)));
    }
}

/// Shows a notification, in place of what the same one sent before, with a sound if it's `loud`. The first time, macOS
/// asks first.
pub fn notify(sender: &str, title: &str, subtitle: &str, body: &str, loud: bool) {
    let Some(center) = center() else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setSubtitle(&NSString::from_str(subtitle));
    content.setBody(&NSString::from_str(body));
    content.setSound(loud.then(UNNotificationSound::defaultSound).as_deref());
    let sender = NSString::from_str(sender);
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&sender, &content, None);
    // It answers at once when the user already did.
    let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
        if let Some(center) = self::center().filter(|_| granted.as_bool()) {
            center.addNotificationRequest_withCompletionHandler(&request, None);
        }
    });
    let wanted = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
    center.requestAuthorizationWithOptions_completionHandler(wanted, &answered);
}

/// None without an app around us: asking for it then ends the program.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

define_class!(
    // SAFETY: NSObject asks nothing of those that come from it, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "SofyaNotificationListener"]
    struct Listener;

    // SAFETY: it asks nothing else.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: the methods have the types that the protocol gives them.
    unsafe impl UNUserNotificationCenterDelegate for Listener {
        /// Without this macOS keeps quiet while the app is in front, whatever tab it shows.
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
        // SAFETY: that's how any object of Objective-C begins.
        unsafe { msg_send![Self::alloc(), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests have no bundle, and neither has a build that's run by hand.
    #[test]
    fn without_an_app_nothing_happens() {
        assert!(center().is_none());
        when_clicked(|_| ());
        notify("main", "title", "", "body", true);
    }
}
