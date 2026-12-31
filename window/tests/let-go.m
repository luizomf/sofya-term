// Releases the clipboards with these names. macOS keeps each one until somebody does that, even after its app is gone.
#import <AppKit/AppKit.h>

int main(int count, char **names) {
    @autoreleasepool {
        for (int at = 1; at < count; at++) [[NSPasteboard pasteboardWithName:@(names[at])] releaseGlobally];
    }
}
