// Takes the place of ssh: it prints what is typed, where the tests read it. A `<` also begins the alternate screen, as
// a tmux on the other side would, and a `>` ends it.
#include <stdio.h>

int main(void) {
    for (int typed; (typed = getchar()) != EOF; fflush(stdout)) {
        putchar(typed);
        if (typed == '<') fputs("\033[?1049h", stderr);
        if (typed == '>') fputs("\033[?1049l", stderr);
    }
}
