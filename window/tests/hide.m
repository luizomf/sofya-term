// Loaded into the app by the tests in tabs/. Its windows never reach the screen or the Dock, and each line of the
// standard input tells it to do something:
//
// - `text ls`: types that and Enter. `keys garden` presses each letter instead.
// - `down 35 p`: presses the key with this code. `again` repeats it, and `up` releases it. After the key may come others
//   that are held, such as `shift+command`, `control` or `option`. `down 36 enter` is Enter.
// - `prefix 7 x`: Control B, and then this key. `prefix 26 & shift` for one that needs Shift and is no letter.
// - `compose ´`: an accent that waits for its letter. `composing` writes to a file whether one still does. `insert é` is what
//   came of it, or any other text that no key types.
// - `hold control`: that one goes down by itself, and stays. `hold nothing`: whatever was down goes up, with no other key.
// - `click 100 300`: that far from the left and from the top. With `command` or `control` after it, that key is held.
// - `grab 100 300`: the button goes down there, and stays. `drag 200 300` moves the mouse with it, and `release 200 300`
//   lets go.
// - `right-click 100 300`: the same with the other button.
// - `point 100 18`: moves the mouse there, with Command held, or with `control` after it.
// - `wheel 700 200 -3`: turns the wheel there, three notches down.
// - `copy ls`: puts this into the clipboard, with `\n` for a line break. The app has a clipboard of its own here.
// - `copy-file /a b.png`: the same for a file, as the Finder does it. `copy-picture /a.png` takes only what is in it.
// - `copied`: writes the text of the clipboard to a file.
// - `drop /a b.png`: drags this file into the window. `drop-at 700 300 /a b.png` says where, as `click` does.
// - `size 700 640`: the new width and height of the window.
// - `focus` and `blur`: the window gets the keyboard, or another app does. Nothing else tells it that here.
// - `answer 7`: a click on the notification of the pane 7.
// - `without-window t shift+command`: waits until there's no window, and presses that, or repeats it with `again+command`.
//   `without-window dock` clicks on the app in the Dock.
// - `quit`: Command Q.
// - `menu File/New Tab`: chooses that in the menus.
// - `offer 17 t`: what macOS does first with a key that has Command: it asks the menus whether they take it. With
//   `offer-beside`, the window about the app has the keyboard, and not the one behind it.
// - `hoard 3`: opens files until only three more can be opened. `hoard none` closes them all.
// - `limit`: writes to a file how many files the app may open.
// - `rested`: writes to a file once the app has done all that it had to do.
// - `turning`: writes to a file where something turns in the window: for each, how far from the left and from the top.
// - `bar-button`: writes to a file what each button at the right end of the title bar says to a mouse that stays, one
//   in each line from the left, or `none` if none shows. `click-bar-button 2` clicks the second from the left, and
//   with no number the last one: the system does that in a title bar, where `click` can't go.
//   `hit 21 14` writes to a file what the window finds for a click that far from its right edge and from its top:
//   `button 3` for the third from the left, `terminal`, or `other` and what it is, as the title bar, where a double
//   click is the system's.
//
// `bar-button`, `composing`, `copied`, `hit`, `limit`, `rested` and `turning` write to a file of that name. Lines with ` then ` between them run at
// once, as in an app that was busy meanwhile.
//
// What would reach the user goes to files, in the folder of the app's state:
//
// - `asked`: the last question, and `enter`: the button that Enter would press. The answer is the second button, which
//   ends what runs, or the first one if there's a file `leave`. If there's a file `keeps`, the question waits until that
//   is gone, and without a `leave` the answer is then the last button, Cancel.
//   What that file says, such as `File/New Tab`, is chosen in the menus while the question is open.
// - `badge`: what the icon in the Dock says, or nothing.
// - `called`: the notifications, one for each line: the pane, the title, the subtitle and the text.
// - `opened`: what the app would have the system open, one for each line.
// - `raised`: whether the last window that asked to be in front is the `first`, which gets all of the above, or
//   `another`.
//
// If there's a file `stays`, the app runs as if it was opened from the Dock, and goes on without a window.
// If there's a file `less-motion`, its user asked the system for that.
// While there's a file `slow`, the app waits wherever it makes a window. While there's a file `windowless`, it gets none.
#import <Cocoa/Cocoa.h>
#import <UserNotifications/UserNotifications.h>
#import <notify.h>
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

// Modifiers that go down or up by themselves. The key is the left Control.
static void hold(NSView *view, NSEventModifierFlags modifiers) {
    [view flagsChanged:[NSEvent keyEventWithType:NSEventTypeFlagsChanged
                                        location:NSZeroPoint
                                   modifierFlags:modifiers
                                       timestamp:0
                                    windowNumber:0
                                         context:nil
                                      characters:@""
                     charactersIgnoringModifiers:@""
                                       isARepeat:NO
                                         keyCode:59]];
}

static void press(NSView *view, NSString *text, NSString *plain, int code, NSEventModifierFlags modifiers) {
    key(view, text, plain, code, modifiers, 'd');
    key(view, text, plain, code, modifiers, 'u');
}

// The key codes of the letters, the same on every Mac.
static int place(unichar letter) {
    static const char keys[] = "asdfhgzxcv\0bqweryt1234";
    for (int code = 0; code < (int)sizeof keys - 1; code++) if (keys[code] == letter) return code;
    return letter == 'n' ? 45 : letter == 'o' ? 31 : letter == ' ' ? 49 : letter == 'm' ? 46 : letter == '.' ? 47 : 0;
}

static NSEvent *at_mouse(NSView *view, double x, double y, NSEventModifierFlags modifiers, NSEventType type) {
    return [NSEvent mouseEventWithType:type
                              location:[view convertPoint:NSMakePoint(x, view.isFlipped ? y : view.bounds.size.height - y)
                                                   toView:nil]
                         modifierFlags:modifiers
                             timestamp:0
                          windowNumber:0
                               context:nil
                           eventNumber:0
                            clickCount:1
                              pressure:1];
}

static void click(NSView *view, double x, double y, NSEventModifierFlags modifiers, BOOL moves_only) {
    [view mouseMoved:at_mouse(view, x, y, modifiers, NSEventTypeMouseMoved)];
    if (moves_only) return;
    [view mouseDown:at_mouse(view, x, y, modifiers, NSEventTypeLeftMouseDown)];
    [view mouseUp:at_mouse(view, x, y, modifiers, NSEventTypeLeftMouseUp)];
}

// A drag in its parts: `grab`, `drag` and `release`.
static void drag(NSView *view, NSString *part, double x, double y) {
    if ([part isEqual:@"grab"]) {
        click(view, x, y, 0, YES);
        [view mouseDown:at_mouse(view, x, y, 0, NSEventTypeLeftMouseDown)];
    } else if ([part isEqual:@"drag"]) {
        [view mouseDragged:at_mouse(view, x, y, 0, NSEventTypeLeftMouseDragged)];
    } else {
        [view mouseUp:at_mouse(view, x, y, 0, NSEventTypeLeftMouseUp)];
    }
}

static void right_click(NSView *view, double x, double y) {
    click(view, x, y, 0, YES);
    NSPoint at = [view convertPoint:NSMakePoint(x, view.isFlipped ? y : view.bounds.size.height - y) toView:nil];
    // An event that AppKit makes for this always says that it was the left button. For the place see `turn`.
    CGPoint place = CGPointMake(at.x, CGDisplayBounds(CGMainDisplayID()).size.height - at.y);
    CGEventRef down = CGEventCreateMouseEvent(NULL, kCGEventRightMouseDown, place, kCGMouseButtonRight);
    CGEventRef up = CGEventCreateMouseEvent(NULL, kCGEventRightMouseUp, place, kCGMouseButtonRight);
    [view rightMouseDown:[NSEvent eventWithCGEvent:down]];
    [view rightMouseUp:[NSEvent eventWithCGEvent:up]];
    CFRelease(down);
    CFRelease(up);
}

static void turn(NSView *view, double x, double y, int up) {
    NSPoint at = [view convertPoint:NSMakePoint(x, view.isFlipped ? y : view.bounds.size.height - y) toView:nil];
    CGEventRef event = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitLine, 1, up);
    // Without a window the place is on the screen, counted from the top.
    CGEventSetLocation(event, CGPointMake(at.x, CGDisplayBounds(CGMainDisplayID()).size.height - at.y));
    [view scrollWheel:[NSEvent eventWithCGEvent:event]];
    CFRelease(event);
}

// A clipboard that no other process has. `pasteboardWithUniqueName` makes the name from the time, so two apps that ask
// at the same instant get the same one. The test releases it, by the folder: see `let_go_of_clipboards`.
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

// The part of a drag that the app asks about.
@interface Drag : NSObject
@property NSPasteboard *draggingPasteboard;
@property NSPoint draggingLocation;
@end
@implementation Drag
@end

// If there's a file `watched`, somebody records the screen. The app finds this function before the one of macOS.
bool CGSIsScreenWatcherPresent(void) {
    NSString *watched = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"watched"];
    return access(watched.fileSystemRepresentation, F_OK) == 0;
}

// In place of the notifications of macOS, which would ask for permission, and of a click on one.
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

// In place of `/usr/bin/open`, which would show a page or a folder, and of `/usr/bin/osascript`, which would show a
// box. The text of a box goes to the file `boxes`.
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

// If there's a file `labels`, each text that the app sets for its window is added to it: names, and messages over a
// terminal.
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

// The network of the machine that runs the tests may change at any time, as when a virtual machine starts there. The app
// would then drop each connection that says nothing for two seconds, and some tests hold one for longer.
static uint32_t listen_to(const char *name, int *file, int flags, int *token) {
    NSString *own = [NSString stringWithFormat:@"sofya-network-%s", getenv("SOFYA_STATE_DIR")];
    BOOL is_network = !strcmp(name, "com.apple.system.config.network_change");
    return notify_register_file_descriptor(is_network ? own.UTF8String : name, file, flags, token);
}

__attribute__((used, section("__DATA,__interpose"))) static const struct {
    const void *mine, *theirs;
} instead[] = {{run, posix_spawnp}, {parent, getppid}, {set, CTLineCreateWithAttributedString},
    {listen_to, notify_register_file_descriptor}};

static char closed;

// The buttons at the right end of the title bar, from the left, if they are where a mouse would find them.
static NSArray<NSButton *> *bar_buttons(NSWindow *window) {
    NSMutableArray<NSButton *> *found = [NSMutableArray array];
    for (NSTitlebarAccessoryViewController *one in window.titlebarAccessoryViewControllers) {
        for (NSView *view in one.view.subviews) {
            if ([view isKindOfClass:NSButton.class] && view.window && !view.hiddenOrHasHiddenAncestor) [found addObject:(NSButton *)view];
        }
    }
    return found;
}

// What a click is for, this far from the right edge of the window and from its top: the window finds it as it does
// for a real click, which it isn't sent here, since it never reached the screen. `click` goes straight to the terminal
// and can't tell that something else of the window would have taken it. A button takes every click that it gets, and
// the bar itself does with a double one what the system does there, such as a zoom.
static NSString *hit(NSWindow *window, double right, double top) {
    NSView *frame = window.contentView.superview;
    NSView *found = [frame hitTest:NSMakePoint(NSMaxX(frame.bounds) - right, NSMaxY(frame.bounds) - top)];
    NSUInteger which = found ? [bar_buttons(window) indexOfObjectIdenticalTo:(NSButton *)found] : NSNotFound;
    if (which != NSNotFound) return [NSString stringWithFormat:@"button %lu", (unsigned long)which + 1];
    if (found == window.contentView || [found isDescendantOf:window.contentView]) return @"terminal";
    return [@"other " stringByAppendingString:NSStringFromClass(found.class) ?: @"nothing"];
}

static BOOL takes_keys(NSWindow *window) {
    return !objc_getAssociatedObject(window, &closed) && [window.contentView respondsToSelector:@selector(insertText:replacementRange:)];
}

static NSEvent *command(NSString *letter, int code, BOOL shift, BOOL again) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown
                            location:NSZeroPoint
                       modifierFlags:NSEventModifierFlagCommand | (shift ? NSEventModifierFlagShift : 0)
                           timestamp:0
                        windowNumber:0
                             context:nil
                          characters:letter
         charactersIgnoringModifiers:letter
                           isARepeat:again
                             keyCode:code];
}

// The app gets these from macOS, and not from a window.
static BOOL press_without_window(NSString *letter, NSString *held) {
    for (NSWindow *window in NSApp.windows) if (takes_keys(window)) return NO;
    if ([letter isEqual:@"dock"]) return [NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO], YES;
    NSEvent *event = command(letter, 0, [held containsString:@"shift"], [held containsString:@"again"]);
    [NSApp postEvent:event atStart:NO];
    return YES;
}

// After this the system refuses to open more files, as it does for an app with many windows.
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

static void find_turning(CALayer *layer, CALayer *whole, NSMutableArray<NSString *> *found) {
    if ([layer animationForKey:@"turn"]) {
        CGPoint at = [layer.superlayer convertPoint:layer.position toLayer:whole];
        if (!whole.contentsAreFlipped) at.y = whole.bounds.size.height - at.y;
        [found addObject:[NSString stringWithFormat:@"%.0f %.0f", at.x, at.y]];
    }
    for (CALayer *one in layer.sublayers) find_turning(one, whole, found);
}

static void tell_turning(NSView *view) {
    NSMutableArray<NSString *> *found = [NSMutableArray array];
    find_turning(view.layer, view.layer, found);
    NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"turning"];
    [[found componentsJoinedByString:@"\n"] writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
}

// Chooses an item as the mouse would. The window in front is the first one meanwhile, since none here ever is.
static NSWindow *in_front, *with_keys;

static void choose(NSWindow *window, NSString *path) {
    NSMenu *menu = NSApp.mainMenu;
    NSMenuItem *item = nil;
    for (NSString *title in [path componentsSeparatedByString:@"/"]) {
        NSUInteger at = [menu.itemArray indexOfObjectPassingTest:^BOOL(NSMenuItem *one, NSUInteger place, BOOL *stop) {
            return [one.submenu ? one.submenu.title : one.title isEqual:title];
        }];
        if (at == NSNotFound) return (void)fprintf(stderr, "no menu has %s\n", path.UTF8String);
        item = menu.itemArray[at];
        menu = item.submenu;
    }
    in_front = with_keys = window;
    if ([(id)item.target validateMenuItem:item]) [NSApp sendAction:item.action to:item.target from:item];
    in_front = with_keys = nil;
}

// winit has the app do the rest of its work, such as to save its windows, right before the main thread would wait. So
// what comes to that thread from there runs after all of it.
static void tell_rest(void) {
    NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"rested"];
    void (^tell)(CFRunLoopObserverRef, CFRunLoopActivity) = ^(CFRunLoopObserverRef own, CFRunLoopActivity now) {
        dispatch_async(dispatch_get_main_queue(), ^{ [@"" writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL]; });
    };
    CFRunLoopObserverRef observer = CFRunLoopObserverCreateWithHandler(NULL, kCFRunLoopBeforeWaiting, false, 0, tell);
    CFRunLoopAddObserver(CFRunLoopGetMain(), observer, kCFRunLoopCommonModes);
    CFRelease(observer);
}

// False if there was no window for it.
static BOOL type(NSString *line) {
    NSArray<NSString *> *words = [line componentsSeparatedByString:@" "];
    if ([words[0] isEqual:@"hoard"]) return hoard(words[1]), YES;
    if ([words[0] isEqual:@"limit"]) return tell_limit(), YES;
    if ([words[0] isEqual:@"rested"]) return tell_rest(), YES;
    if ([words[0] isEqual:@"without-window"]) return press_without_window(words[1], words.lastObject);
    for (NSWindow *window in NSApp.windows) {
        NSView *view = window.contentView;
        if (!takes_keys(window)) continue;
        if ([words[0] isEqual:@"turning"]) {
            tell_turning(view);
        } else if ([words[0] isEqual:@"text"]) {
            [(id)view insertText:[line substringFromIndex:5] replacementRange:NSMakeRange(NSNotFound, 0)];
            press(view, @"\r", @"\r", 36, 0);
        } else if ([words[0] isEqual:@"keys"]) {
            for (NSUInteger at = 5; at < line.length; at++) {
                NSString *letter = [line substringWithRange:NSMakeRange(at, 1)];
                press(view, letter, letter, place([line characterAtIndex:at]), 0);
            }
        } else if ([words[0] isEqual:@"hold"]) {
            hold(view, [words[1] isEqual:@"control"] ? NSEventModifierFlagControl : 0);
        } else if ([words[0] isEqual:@"click"]) {
            NSString *held = words.count > 3 ? words[3] : @"";
            BOOL command = [held isEqual:@"command"], control = [held isEqual:@"control"];
            NSEventModifierFlags flags = command ? NSEventModifierFlagCommand : control ? NSEventModifierFlagControl : 0;
            click(view, words[1].doubleValue, words[2].doubleValue, flags, NO);
        } else if ([@[ @"grab", @"drag", @"release" ] containsObject:words[0]]) {
            drag(view, words[0], words[1].doubleValue, words[2].doubleValue);
        } else if ([words[0] isEqual:@"right-click"]) {
            right_click(view, words[1].doubleValue, words[2].doubleValue);
        } else if ([words[0] isEqual:@"point"]) {
            NSEventModifierFlags flags = words.count > 3 ? NSEventModifierFlagControl : NSEventModifierFlagCommand;
            click(view, words[1].doubleValue, words[2].doubleValue, flags, YES);
        } else if ([words[0] isEqual:@"wheel"]) {
            turn(view, words[1].doubleValue, words[2].doubleValue, words[3].intValue);
        } else if ([words[0] isEqual:@"compose"]) {
            [(id)view setMarkedText:words[1] selectedRange:NSMakeRange(1, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
        } else if ([words[0] isEqual:@"insert"]) {
            [(id)view insertText:[line substringFromIndex:7] replacementRange:NSMakeRange(NSNotFound, 0)];
        } else if ([words[0] isEqual:@"composing"]) {
            NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:words[0]];
            NSString *answer = [(id)view hasMarkedText] ? @"yes" : @"no";
            [answer writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        } else if ([words[0] isEqual:@"bar-button"]) {
            NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:words[0]];
            NSMutableArray<NSString *> *say = [NSMutableArray array];
            for (NSButton *one in bar_buttons(window)) [say addObject:one.toolTip ?: @""];
            NSString *answer = say.count ? [say componentsJoinedByString:@"\n"] : @"none";
            [answer writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        } else if ([words[0] isEqual:@"click-bar-button"]) {
            NSArray<NSButton *> *all = bar_buttons(window);
            NSUInteger which = words.count > 1 ? (NSUInteger)words[1].integerValue : all.count;
            if (which >= 1 && which <= all.count) [all[which - 1] performClick:nil];
        } else if ([words[0] isEqual:@"hit"]) {
            NSString *file = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:words[0]];
            NSString *found = hit(window, words[1].doubleValue, words[2].doubleValue);
            [found writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:NULL];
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
        } else if ([words[0] hasPrefix:@"drop"]) {
            BOOL has_place = [words[0] isEqual:@"drop-at"];
            NSPoint at = has_place ? NSMakePoint(words[1].doubleValue, words[2].doubleValue) : NSZeroPoint;
            NSArray<NSString *> *file = [words subarrayWithRange:NSMakeRange(has_place ? 3 : 1, words.count - (has_place ? 3 : 1))];
            Drag *drag = [Drag new];
            drag.draggingPasteboard = board(@"dragged");
            drag.draggingLocation = [view convertPoint:at toView:nil];
            put_file(drag.draggingPasteboard, [file componentsJoinedByString:@" "]);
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
        } else if ([words[0] hasPrefix:@"offer"]) {
            static NSPanel *about;
            about = about ?: [NSPanel new];
            in_front = window;
            with_keys = [words[0] isEqual:@"offer"] ? window : about;
            [NSApp.mainMenu performKeyEquivalent:command(words[2], words[1].intValue, NO, NO)];
            in_front = with_keys = nil;
        } else if ([words[0] isEqual:@"menu"]) {
            choose(window, [line substringFromIndex:5]);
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
            BOOL shift = words.count > 3 || ![words[2] isEqual:words[2].lowercaseString];
            press(view, @"\x02", @"b", 11, NSEventModifierFlagControl);
            press(view, words[2], words[2], words[1].intValue, shift ? NSEventModifierFlagShift : 0);
        }
        return YES;
    }
    return NO;
}

typedef id (*Init)(__attribute__((ns_consumed)) id, SEL, NSRect, NSWindowStyleMask, NSBackingStoreType, BOOL)
    __attribute__((ns_returns_retained));
static Init make_window;

__attribute__((ns_returns_retained)) static id make_or_fail(
    __attribute__((ns_consumed)) id window, SEL name, NSRect inside, NSWindowStyleMask mask, NSBackingStoreType store, BOOL late) {
    NSString *windowless = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"windowless"];
    if (access(windowless.fileSystemRepresentation, F_OK) == 0) return nil;
    return make_window(window, name, inside, mask, store, late);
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
    NSString *badge = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"badge"];
    replace(NSDockTile.class, @selector(setBadgeLabel:), ^(NSDockTile *tile, NSString *label) {
        [label ?: @"" writeToFile:badge atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    });
    replace(NSWorkspace.class, @selector(accessibilityDisplayShouldReduceMotion), ^BOOL(id workspace) {
        NSString *less = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"less-motion"];
        return access(less.fileSystemRepresentation, F_OK) == 0;
    });
    Method init = class_getInstanceMethod(NSWindow.class, @selector(initWithContentRect:styleMask:backing:defer:));
    make_window = (Init)method_setImplementation(init, (IMP)make_or_fail);
    NSString *slow = [@(getenv("SOFYA_STATE_DIR")) stringByAppendingPathComponent:@"slow"];
    void (*title)(id, SEL, id) = (void *)[NSWindow instanceMethodForSelector:@selector(setTitle:)];
    replace(NSWindow.class, @selector(setTitle:), ^(id window, NSString *text) {
        while (access(slow.fileSystemRepresentation, F_OK) == 0) usleep(10000);
        title(window, @selector(setTitle:), text);
    });
    replace(NSWindow.class, @selector(makeKeyAndOrderFront:), ^(NSWindow *window, id sender) {
        NSUInteger first = [NSApp.windows indexOfObjectPassingTest:^BOOL(NSWindow *one, NSUInteger at, BOOL *stop) { return takes_keys(one); }];
        NSString *which = first != NSNotFound && NSApp.windows[first] == window ? @"first" : @"another";
        [which writeToFile:raised atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    });
    // Otherwise the app would never ask for a window to be in front. Only the app gets this answer: AppKit would tell
    // other apps of a window that they can't find, and macOS sometimes ends an app that does so.
    BOOL (*is_visible)(id, SEL) = (void *)[NSWindow instanceMethodForSelector:@selector(isVisible)];
    replace(NSWindow.class, @selector(isVisible), ^BOOL(id window) {
        Dl_info asks;
        BOOL is_app = dladdr(__builtin_return_address(0), &asks) && asks.dli_fbase == _NSGetMachExecuteHeader();
        return is_app || is_visible(window, @selector(isVisible));
    });
    // On macOS 26 a closed window may still be in the list for many seconds, and nobody can type there.
    void (*close)(id, SEL) = (void *)[NSWindow instanceMethodForSelector:@selector(close)];
    replace(NSWindow.class, @selector(close), ^(NSWindow *window) {
        objc_setAssociatedObject(window, &closed, @YES, OBJC_ASSOCIATION_RETAIN);
        close(window, @selector(close));
    });
    replace(NSWindow.class, @selector(orderFront:), nothing_for);
    replace(NSWindow.class, @selector(orderFrontRegardless), nothing);
    replace(NSWindow.class, @selector(orderWindow:relativeTo:), ^(id window, NSInteger place, NSInteger other) {});
    replace(NSWindow.class, @selector(isKeyWindow), ^BOOL(id window) { return YES; });
    NSWindow *(*front)(id, SEL) = (void *)[NSApplication instanceMethodForSelector:@selector(mainWindow)];
    replace(NSApplication.class, @selector(mainWindow), ^NSWindow *(id app) { return in_front ?: front(app, @selector(mainWindow)); });
    NSWindow *(*keys)(id, SEL) = (void *)[NSApplication instanceMethodForSelector:@selector(keyWindow)];
    replace(NSApplication.class, @selector(keyWindow), ^NSWindow *(id app) { return with_keys ?: keys(app, @selector(keyWindow)); });
    // The system stores the font size for all apps of whoever runs the tests, those of another checkout too.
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
        NSString *item = [NSString stringWithContentsOfFile:keeps encoding:NSUTF8StringEncoding error:NULL];
        for (NSWindow *window in item.length ? NSApp.windows : @[]) if (takes_keys(window)) choose(window, item);
        [[alert messageText] writeToFile:asked atomically:YES encoding:NSUTF8StringEncoding error:NULL];
        BOOL waits = NO;
        while (access(keeps.fileSystemRepresentation, F_OK) == 0) {
            waits = YES;
            [NSRunLoop.currentRunLoop runMode:NSModalPanelRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
        }
        if (access(leave.fileSystemRepresentation, F_OK) == 0) return NSAlertFirstButtonReturn;
        return waits ? NSAlertFirstButtonReturn + (NSInteger)alert.buttons.count - 1 : NSAlertSecondButtonReturn;
    });
    // Notifications need a bundle, and there's none here.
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
            for (__block NSUInteger done = 0; done < parts.count; done < parts.count ? usleep(10000) : 0) {
                dispatch_sync(dispatch_get_main_queue(), ^{ while (done < parts.count && type(parts[done])) done++; });
            }
        }
    }];
}
