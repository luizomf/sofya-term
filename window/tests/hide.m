// Loaded into the app by tabs.rs: its windows never reach the screen or the Dock, and it's typed in by lines of the
// standard input. `text ls` is that and Enter, and `prefix 7 x` is Control B and the key 7, which types an x.
// `keys garden` presses each letter, `down 35 p` a key that stays down, and `again` and `up` go on with it. After any
// of these three, `shift+command`, `control` or `option` are down too, and `down 36 enter` is Enter. `click 100 300` is one that far
// from the left and from the top, and `copy ls` puts that in a clipboard of its own, which is all that the app sees, with a `\n` for the end of a line.
// `copy-file /a b.png` puts a file there, as the Finder does, `copy-picture /a.png` only what's in it, and `drop /a b.png` drags one in.
// `copied` has a file of that name say what text is in it.
// `quit` is Command Q, and to a question the answer is the second one, which ends what runs, and the question goes to a file, `asked`. With a file `leave` it's the first one. What Enter would press goes to `enter`. `size 700 640` is how wide and how high the window is from then on, and `compose ´` an accent that waits for its letter. `composing` has a file of that name say whether one still does. `wheel 700 200 -3` turns the wheel there, three notches down.
// `point 100 18` holds Command over that place, and `click 100 18 command` clicks there with it down. What the app would open in another one
// goes to a file, `opened`, a line for each, and nothing opens.
// `without-window t shift+command` waits until there's no window, and presses that. With a file `stays` the app is as one that was opened
// from the Dock, and goes on then. `without-window dock` is a click on it there.
// What it would notify goes to a file, `called`: the window, the title, what's under it and the text, a line for each. `answer 7` is a
// click on that of the window 7. `focus` has the window know that it has the keyboard, which nothing else tells it here, and `blur`
// that another app does. Of a window that asks to be in front a file, `raised`, says whether it's the `first`,
// which is where all of this is typed, or `another`.
// With a file `keeps` a question waits until that goes, and then the answer is the last one, which is Cancel.
// `hoard 3` opens files until there's room for three more, and `hoard none` lets go of them all. `limit` has a file of that name say
// how many the app may open.
// What has ` then ` in between comes all at once, as to an app that was busy meanwhile.
#import <Cocoa/Cocoa.h>
#import <UserNotifications/UserNotifications.h>
#import <crt_externs.h>
#import <dlfcn.h>
#import <objc/runtime.h>
#import <spawn.h>
#import <sys/resource.h>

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
    return letter == 'n' ? 45 : letter == 'o' ? 31 : letter == ' ' ? 49 : letter == 'm' ? 46 : letter == '.' ? 47 : 0;
}

static void click(NSView *view, double x, double y, NSEventModifierFlags modifiers, BOOL moves_only) {
    NSPoint at = [view convertPoint:NSMakePoint(x, view.isFlipped ? y : view.bounds.size.height - y) toView:nil];
    NSEvent * (^event)(NSEventType) = ^(NSEventType type) {
        return [NSEvent mouseEventWithType:type
                                  location:at
                             modifierFlags:modifiers
                                 timestamp:0
                              windowNumber:0
                                   context:nil
                               eventNumber:0
                                clickCount:1
                                  pressure:1];
    };
    [view mouseMoved:event(NSEventTypeMouseMoved)];
    if (moves_only) return;
    [view mouseDown:event(NSEventTypeLeftMouseDown)];
    [view mouseUp:event(NSEventTypeLeftMouseUp)];
}

static void turn(NSView *view, double x, double y, int up) {
    NSPoint at = [view convertPoint:NSMakePoint(x, view.isFlipped ? y : view.bounds.size.height - y) toView:nil];
    CGEventRef event = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitLine, 1, up);
    // Of one that has no window, the place is on the screen, and is told from the top.
    CGEventSetLocation(event, CGPointMake(at.x, CGDisplayBounds(CGMainDisplayID()).size.height - at.y));
    [view scrollWheel:[NSEvent eventWithCGEvent:event]];
    CFRelease(event);
}

// One that no other process has. A `pasteboardWithUniqueName` has the time for a name, and two apps that ask at the same
// instant get the same. Whoever started this lets go of it, by the folder: see `let_go_of_clipboards`.
static NSPasteboard *board(NSString *name) {
    return [NSPasteboard pasteboardWithName:[NSString stringWithFormat:@"sofya-%@-%s", name, getenv("SOFYA_STATE_DIR")]];
}

static NSPasteboard *clipboard(void) {
    static NSPasteboard *own;
    return own = own ?: board(@"copied");
}

static void put_file(NSPasteboard *board, NSString *path) {
    NSPasteboardItem *item = [NSPasteboardItem new];
    [item setString:[NSURL fileURLWithPath:path].absoluteString forType:NSPasteboardTypeFileURL];
    [item setString:path.lastPathComponent forType:NSPasteboardTypeString];
    [board clearContents];
    [board writeObjects:@[item]];
}

// As much of a drag as the app asks about.
@interface Drag : NSObject
@property NSPasteboard *draggingPasteboard;
@end
@implementation Drag
@end

// With a file `watched` somebody records the screen: this one is found before the one of macOS.
bool CGSIsScreenWatcherPresent(void) {
    NSString *watched = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"watched"];
    return access(watched.fileSystemRepresentation, F_OK) == 0;
}

// Stands for the notifications of macOS, which would ask somebody whether it may, and for a click on one.
@interface Center : NSObject
@property(weak) id<UNUserNotificationCenterDelegate> delegate;
@property(copy) NSString *identifier;
@end

@implementation Center
- (void)requestAuthorizationWithOptions:(UNAuthorizationOptions)options completionHandler:(void (^)(BOOL, NSError *))answer {
    answer(YES, nil);
}
- (void)addNotificationRequest:(UNNotificationRequest *)request withCompletionHandler:(void (^)(NSError *))done {
    UNNotificationContent *content = request.content;
    NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"called"];
    FILE *called = fopen(file.fileSystemRepresentation, "a");
    NSArray *parts = @[request.identifier, content.title, content.subtitle, content.body];
    fprintf(called, "%s\n", [parts componentsJoinedByString:@"|"].UTF8String);
    fclose(called);
}
- (id)notification { return self; }
- (id)request { return self; }
@end

static Center *center(void) {
    static Center *own;
    return own = own ?: [Center new];
}

// Stands for `/usr/bin/open`, which would show a page or a folder to whoever is there, and for `/usr/bin/osascript`, which would show a
// box. What that one says goes to a file too, `boxes`.
static int run(pid_t *pid, const char *path, const posix_spawn_file_actions_t *files, const posix_spawnattr_t *how,
    char *const words[], char *const environment[]) {
    BOOL opens = !strcmp(path, "/usr/bin/open");
    if (opens || !strcmp(path, "/usr/bin/osascript")) {
        NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:opens ? @"opened" : @"boxes"];
        FILE *opened = fopen(file.fileSystemRepresentation, "a");
        for (int word = 1; words[word]; word++) fprintf(opened, "%s%c", words[word], words[word + 1] ? ' ' : '\n');
        fclose(opened);
        path = "/usr/bin/true";
    }
    return posix_spawnp(pid, path, files, how, words, environment);
}

// With a file `labels` each text that the app sets for its window goes there, a line for each: names, and what it says over a terminal.
static CTLineRef set(CFAttributedStringRef text) {
    NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"labels"];
    int labels = open(file.fileSystemRepresentation, O_WRONLY | O_APPEND | O_CLOEXEC);
    if (labels >= 0) {
        dprintf(labels, "%s\n", ((__bridge NSAttributedString *)text).string.UTF8String);
        close(labels);
    }
    return CTLineCreateWithAttributedString(text);
}

static pid_t parent(void) {
    NSString *stays = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"stays"];
    return access(stays.fileSystemRepresentation, F_OK) == 0 ? 1 : getppid();
}

__attribute__((used, section("__DATA,__interpose"))) static const struct {
    const void *mine, *theirs;
} instead[] = {{run, posix_spawnp}, {parent, getppid}, {set, CTLineCreateWithAttributedString}};

static BOOL takes_keys(NSWindow *window) {
    return [window.contentView respondsToSelector:@selector(insertText:replacementRange:)];
}

// The app hears of these from macOS, and not from a window.
static BOOL press_without_window(NSString *letter, NSString *held) {
    for (NSWindow *window in NSApp.windows) if (takes_keys(window)) return NO;
    if ([letter isEqual:@"dock"]) return [NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO], YES;
    BOOL shift = [held containsString:@"shift"];
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown
                                      location:NSZeroPoint
                                 modifierFlags:NSEventModifierFlagCommand | (shift ? NSEventModifierFlagShift : 0)
                                     timestamp:0
                                  windowNumber:0
                                       context:nil
                                    characters:letter
                   charactersIgnoringModifiers:letter
                                     isARepeat:NO
                                       keyCode:0];
    [NSApp postEvent:event atStart:NO];
    return YES;
}

// The system says no to whatever opens a file next, as it does to an app with many windows.
static void hoard(NSString *left) {
    static int hoarded[1 << 16], count;
    while (count > 0) close(hoarded[--count]);
    if ([left isEqual:@"none"]) return;
    int most = sizeof hoarded / sizeof *hoarded;
    while (count < most && (hoarded[count] = fcntl(STDIN_FILENO, F_DUPFD_CLOEXEC, 0)) >= 0) count++;
    for (int room = left.intValue; room > 0 && count > 0; room--) close(hoarded[--count]);
}

static void tell_limit(void) {
    struct rlimit limit;
    getrlimit(RLIMIT_NOFILE, &limit);
    NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"limit"];
    [@(limit.rlim_cur).stringValue writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
}

// Whether there was a window to take it.
static BOOL type(NSString *line) {
    NSArray<NSString *> *words = [line componentsSeparatedByString:@" "];
    if ([words[0] isEqual:@"hoard"]) return hoard(words[1]), YES;
    if ([words[0] isEqual:@"limit"]) return tell_limit(), YES;
    if ([words[0] isEqual:@"without-window"]) return press_without_window(words[1], words.lastObject);
    for (NSWindow *window in NSApp.windows) {
        NSView *view = window.contentView;
        if (!takes_keys(window)) continue;
        if ([words[0] isEqual:@"text"]) {
            [(id)view insertText:[line substringFromIndex:5] replacementRange:NSMakeRange(NSNotFound, 0)];
            press(view, @"\r", @"\r", 36, 0);
        } else if ([words[0] isEqual:@"keys"]) {
            for (NSUInteger at = 5; at < line.length; at++) {
                NSString *letter = [line substringWithRange:NSMakeRange(at, 1)];
                press(view, letter, letter, place([line characterAtIndex:at]), 0);
            }
        } else if ([words[0] isEqual:@"click"]) {
            click(view, words[1].doubleValue, words[2].doubleValue, words.count > 3 ? NSEventModifierFlagCommand : 0, NO);
        } else if ([words[0] isEqual:@"point"]) {
            click(view, words[1].doubleValue, words[2].doubleValue, NSEventModifierFlagCommand, YES);
        } else if ([words[0] isEqual:@"wheel"]) {
            turn(view, words[1].doubleValue, words[2].doubleValue, words[3].intValue);
        } else if ([words[0] isEqual:@"compose"]) {
            [(id)view setMarkedText:words[1] selectedRange:NSMakeRange(1, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
        } else if ([words[0] isEqual:@"composing"]) {
            NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:words[0]];
            NSString *answer = [(id)view hasMarkedText] ? @"yes" : @"no";
            [answer writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        } else if ([words[0] isEqual:@"size"]) {
            [window setContentSize:NSMakeSize(words[1].doubleValue, words[2].doubleValue)];
        } else if ([words[0] isEqual:@"copy"]) {
            [clipboard() clearContents];
            [clipboard() setString:[words[1] stringByReplacingOccurrencesOfString:@"\\n" withString:@"\n"] forType:NSPasteboardTypeString];
        } else if ([words[0] isEqual:@"copied"]) {
            NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:words[0]];
            NSString *text = [clipboard() stringForType:NSPasteboardTypeString] ?: @"";
            [text writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        } else if ([words[0] isEqual:@"copy-file"]) {
            put_file(clipboard(), [line substringFromIndex:10]);
        } else if ([words[0] isEqual:@"copy-picture"]) {
            [clipboard() clearContents];
            [clipboard() setData:[NSData dataWithContentsOfFile:[line substringFromIndex:13]] forType:NSPasteboardTypePNG];
        } else if ([words[0] isEqual:@"drop"]) {
            Drag *drag = [Drag new];
            drag.draggingPasteboard = board(@"dragged");
            put_file(drag.draggingPasteboard, [line substringFromIndex:5]);
            [(id)view performDragOperation:(id)drag];
        } else if ([words[0] isEqual:@"focus"]) {
            [window.delegate windowDidBecomeKey:[NSNotification notificationWithName:NSWindowDidBecomeKeyNotification object:window]];
        } else if ([words[0] isEqual:@"blur"]) {
            [window.delegate windowDidResignKey:[NSNotification notificationWithName:NSWindowDidResignKeyNotification object:window]];
        } else if ([words[0] isEqual:@"answer"]) {
            Center *click = [Center new];
            click.identifier = words[1];
            id<UNUserNotificationCenterDelegate> app = center().delegate;
            [app userNotificationCenter:(id)center() didReceiveNotificationResponse:(id)click withCompletionHandler:^{}];
        } else if ([words[0] isEqual:@"quit"]) {
            dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
        } else if (![words[0] isEqual:@"prefix"]) {
            NSString *letter = [words[2] isEqual:@"enter"] ? @"\r" : words[2], *held = words.count > 3 ? words[3] : @"";
            BOOL control = [held containsString:@"control"], shift = [held containsString:@"shift"];
            NSEventModifierFlags modifiers = control ? NSEventModifierFlagControl : 0;
            if (shift) modifiers |= NSEventModifierFlagShift;
            if ([held containsString:@"command"]) modifiers |= NSEventModifierFlagCommand;
            if ([held containsString:@"option"]) modifiers |= NSEventModifierFlagOption;
            NSString *text = control ? [NSString stringWithFormat:@"%c", [letter characterAtIndex:0] & 0x1f] : letter;
            key(view, shift ? text.uppercaseString : text, letter, words[1].intValue, modifiers, [words[0] characterAtIndex:0]);
        } else {
            BOOL shift = ![words[2] isEqual:words[2].lowercaseString];
            press(view, @"\x02", @"b", 11, NSEventModifierFlagControl);
            press(view, words[2], words[2], words[1].intValue, shift ? NSEventModifierFlagShift : 0);
        }
        return YES;
    }
    return NO;
}

__attribute__((constructor)) static void start(void) {
    unsetenv("DYLD_INSERT_LIBRARIES"); // it's not for the shells
    NSString *asked = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"asked"];
    NSString *leave = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"leave"];
    NSString *enter = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"enter"];
    NSString *keeps = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"keeps"];
    void (^nothing)(id) = ^(id window) {};
    void (^nothing_for)(id, id) = ^(id window, id sender) {};
    NSString *raised = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"raised"];
    replace(NSWindow.class, @selector(makeKeyAndOrderFront:), ^(NSWindow *window, id sender) {
        NSUInteger first = [NSApp.windows indexOfObjectPassingTest:^BOOL(NSWindow *one, NSUInteger at, BOOL *stop) { return takes_keys(one); }];
        NSString *which = first != NSNotFound && NSApp.windows[first] == window ? @"first" : @"another";
        [which writeToFile:raised atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    });
    // Or the app asks none to be in front. Only the app hears that: AppKit would tell other apps of a window that they can't find, and
    // now and then macOS ends whoever does.
    BOOL (*is_visible)(id, SEL) = (void *)[NSWindow instanceMethodForSelector:@selector(isVisible)];
    replace(NSWindow.class, @selector(isVisible), ^BOOL(id window) {
        Dl_info asks;
        BOOL is_app = dladdr(__builtin_return_address(0), &asks) && asks.dli_fbase == _NSGetMachExecuteHeader();
        return is_app || is_visible(window, @selector(isVisible));
    });
    replace(NSWindow.class, @selector(orderFront:), nothing_for);
    replace(NSWindow.class, @selector(orderFrontRegardless), nothing);
    replace(NSWindow.class, @selector(orderWindow:relativeTo:), ^(id window, NSInteger place, NSInteger other) {});
    replace(NSWindow.class, @selector(isKeyWindow), ^BOOL(id window) { return YES; });
    // The system keeps the size of the letters for all the apps of whoever runs the tests, those of another checkout too.
    replace(NSUserDefaults.class, @selector(setFloat:forKey:), ^(id defaults, float number, NSString *name) {});
    float (*kept)(id, SEL, id) = (void *)[NSUserDefaults instanceMethodForSelector:@selector(floatForKey:)];
    replace(NSUserDefaults.class, @selector(floatForKey:), ^float(id defaults, NSString *name) {
        return [name hasPrefix:@"FontSize"] ? 0 : kept(defaults, @selector(floatForKey:), name);
    });
    replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(id app, BOOL others) {});
    Class boards = object_getClass(NSPasteboard.class);
    replace(boards, @selector(generalPasteboard), ^NSPasteboard *(id board) { return clipboard(); });
    replace(NSAlert.class, @selector(runModal), ^NSModalResponse(NSAlert *alert) {
        for (NSButton *one in alert.buttons)
            if ([one.keyEquivalent isEqual:@"\r"] && !(one.keyEquivalentModifierMask & NSEventModifierFlagCommand))
                [one.title writeToFile:enter atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        [[alert messageText] writeToFile:asked atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        BOOL waits = NO;
        while (access(keeps.fileSystemRepresentation, F_OK) == 0) {
            waits = YES;
            [NSRunLoop.currentRunLoop runMode:NSModalPanelRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
        }
        if (waits) return NSAlertFirstButtonReturn + (NSInteger)alert.buttons.count - 1;
        return access(leave.fileSystemRepresentation, F_OK) == 0 ? NSAlertFirstButtonReturn : NSAlertSecondButtonReturn;
    });
    // It takes a bundle to have notifications, and here there's none.
    replace(NSBundle.class, @selector(bundleIdentifier), ^NSString *(NSBundle *bundle) {
        return bundle == NSBundle.mainBundle ? @"sofya.test" : bundle.infoDictionary[@"CFBundleIdentifier"];
    });
    Class centers = object_getClass(UNUserNotificationCenter.class);
    replace(centers, @selector(currentNotificationCenter), ^id(id class) { return center(); });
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
            NSArray<NSString *> *parts = [said componentsSeparatedByString:@" then "];
            // An app that has just started has no window yet.
            for (__block NSUInteger done = 0; done < parts.count; done < parts.count ? usleep(10000) : 0) {
                dispatch_sync(dispatch_get_main_queue(), ^{ while (done < parts.count && type(parts[done])) done++; });
            }
        }
    }];
}
