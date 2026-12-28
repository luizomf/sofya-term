// Stands for an ssh, by its name: what's typed goes to its output, where tabs.rs reads it. A line with `<` in it also
// begins a program that takes the alternate screen, as a tmux at the other side, and one with `>` ends that.
#include <stdio.h>

int main(void) {
    for (int typed; (typed = getchar()) != EOF; fflush(stdout)) {
        putchar(typed);
        if (typed == '<') fputs("\033[?1049h", stderr);
        if (typed == '>') fputs("\033[?1049l", stderr);
    }
}
