// Loaded into the app by tabs.rs: its windows never reach the screen or the Dock, and it's typed in by lines of the
// standard input. `text ls` is that and Enter, and `prefix 7 x` is Control B and the key 7, which types an x.
// `keys garden` presses each letter, `down 35 p` a key that stays down, and `again` and `up` go on with it. A
// Command after any of these three holds that one too, and `down 36 enter` is Enter.
#import <Cocoa/Cocoa.h>
#import <objc/runtime.h>

static void replace(Class class, SEL name, id block) {
    Method method = class_getInstanceMethod(class, name);
    class_replaceMethod(class, name, imp_implementationWithBlock(block), method_getTypeEncoding(method));
}

static void key(NSView *view, NSString *text, NSString *plain, int code, NSEventModifierFlags modifiers, char how) {
    BOOL up = how == 'u';
    NSEvent *event = [NSEvent keyEventWithType:up ? NSEventTypeKeyUp : NSEventTypeKeyDown
                                      location:NSZeroPoint
                                 modifierFlags:modifiers
                                     timestamp:0
                                  windowNumber:0
                                       context:nil
                                    characters:text
                   charactersIgnoringModifiers:plain
                                     isARepeat:how == 'a'
                                       keyCode:code];
    up ? [view keyUp:event] : [view keyDown:event];
}

static void press(NSView *view, NSString *text, NSString *plain, int code, NSEventModifierFlags modifiers) {
    key(view, text, plain, code, modifiers, 'd');
    key(view, text, plain, code, modifiers, 'u');
}

// Where the letters are on the keyboard that every Mac knows.
static int place(unichar letter) {
    static const char keys[] = "asdfhgzxcv\0bqweryt1234";
    for (int code = 0; code < (int)sizeof keys - 1; code++) if (keys[code] == letter) return code;
    return letter == 'n' ? 45 : letter == 'o' ? 31 : letter == ' ' ? 49 : 0;
}

static void type(NSString *line) {
    NSArray<NSString *> *words = [line componentsSeparatedByString:@" "];
    for (NSWindow *window in NSApp.windows) {
        NSView *view = window.contentView;
        if (![view respondsToSelector:@selector(insertText:replacementRange:)]) continue;
        if ([words[0] isEqual:@"text"]) {
            [(id)view insertText:[line substringFromIndex:5] replacementRange:NSMakeRange(NSNotFound, 0)];
            press(view, @"\r", @"\r", 36, 0);
        } else if ([words[0] isEqual:@"keys"]) {
            for (NSUInteger at = 5; at < line.length; at++) {
                NSString *letter = [line substringWithRange:NSMakeRange(at, 1)];
                press(view, letter, letter, place([line characterAtIndex:at]), 0);
            }
        } else if (![words[0] isEqual:@"prefix"]) {
            NSString *letter = [words[2] isEqual:@"enter"] ? @"\r" : words[2];
            NSEventModifierFlags modifiers = words.count > 3 ? NSEventModifierFlagCommand : 0;
            key(view, letter, letter, words[1].intValue, modifiers, [words[0] characterAtIndex:0]);
        } else {
            BOOL shift = ![words[2] isEqual:words[2].lowercaseString];
            press(view, @"\x02", @"b", 11, NSEventModifierFlagControl);
            press(view, words[2], words[2], words[1].intValue, shift ? NSEventModifierFlagShift : 0);
        }
        return;
    }
}

__attribute__((constructor)) static void start(void) {
    unsetenv("DYLD_INSERT_LIBRARIES"); // it's not for the shells
    void (^nothing)(id) = ^(id window) {};
    void (^nothing_for)(id, id) = ^(id window, id sender) {};
    replace(NSWindow.class, @selector(makeKeyAndOrderFront:), nothing_for);
    replace(NSWindow.class, @selector(orderFront:), nothing_for);
    replace(NSWindow.class, @selector(orderFrontRegardless), nothing);
    replace(NSWindow.class, @selector(orderWindow:relativeTo:), ^(id window, NSInteger place, NSInteger other) {});
    replace(NSWindow.class, @selector(isKeyWindow), ^BOOL(id window) { return YES; });
    replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(id app, BOOL others) {});
    replace(NSAlert.class, @selector(runModal), ^NSModalResponse(id alert) { return NSAlertSecondButtonReturn; });
    SEL policy = @selector(setActivationPolicy:);
    BOOL (*set)(id, SEL, NSInteger) = (void *)class_getMethodImplementation(NSApplication.class, policy);
    replace(NSApplication.class, policy, ^BOOL(id app, NSInteger wanted) {
        return set(app, policy, NSApplicationActivationPolicyProhibited);
    });
    [NSThread detachNewThreadWithBlock:^{
        char *line = NULL;
        size_t room = 0;
        for (ssize_t length; (length = getline(&line, &room, stdin)) > 0;) {
            line[length - 1] = 0;
            NSString *said = @(line);
            dispatch_sync(dispatch_get_main_queue(), ^{ type(said); });
        }
    }];
}
