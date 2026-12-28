// Stands for ssh, by its name, where a machine is a folder: `$FAR/box` is the one that `box` names, with a `home` and a
// `state`. With a line it runs that there, and with none a shell, in a terminal of its own, as ssh does. While there's a
// `cut` in the folder of the machine there's no way to it, and what was open ends as when a network goes. Tests of the
// app put it before the real one: see tabs/far.rs.
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/select.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>
#include <util.h>

static char far[1024];
static struct termios before;
static int raw;

static int is_cut(void) {
    char path[1100];
    snprintf(path, sizeof path, "%s/cut", far);
    return access(path, F_OK) == 0;
}

static void go(const char *line, int has_terminal) {
    static char home[1100], state[1100], place[4096], path[4200], all[1200], lang[] = "LANG=en_US.UTF-8";
    snprintf(place, sizeof place, "%s/home", far);
    snprintf(home, sizeof home, "HOME=%s", place);
    snprintf(path, sizeof path, "PATH=%s/.local/bin:%s/bin:/usr/bin:/bin", place, getenv("FAR"));
    if (chdir(place)) _exit(255);
    snprintf(place, sizeof place, "%s/state", far);
    char real[4096];
    snprintf(state, sizeof state, "SOFYA_STATE_DIR=%s", realpath(place, real) ? real : place);
    snprintf(all, sizeof all, "FAR=%s", getenv("FAR"));
    char *environment[] = {home, state, path, all, lang, "SHELL=/bin/sh", "PS1=$ ", "TERM=xterm-256color",
        "SSH_CONNECTION=127.0.0.1 1 127.0.0.1 22", has_terminal ? "SSH_TTY=/dev/tty" : NULL, NULL};
    char *run[] = {"sh", line ? "-c" : NULL, (char *)line, NULL};
    execve("/bin/sh", run, environment);
    _exit(255);
}

static int leave(pid_t child, const char *said) {
    if (raw) tcsetattr(0, TCSANOW, &before);
    kill(child, SIGKILL);
    fprintf(stderr, "%s\n", said);
    return 255;
}

static int code(int status) { return WIFEXITED(status) ? WEXITSTATUS(status) : 255; }

int main(int count, char **words) {
    int at = 1;
    for (; at < count && words[at][0] == '-'; at++) {
        if (!strcmp(words[at], "--")) { at++; break; }
        if (strchr("BbcDEeFIiJLlmOopQRSWw", words[at][1]) && !words[at][2]) at++;
    }
    if (at >= count) return 255;
    snprintf(far, sizeof far, "%s/%s", getenv("FAR"), words[at]);
    if (access(far, F_OK)) return fprintf(stderr, "ssh: Could not resolve hostname %s\n", words[at]), 255;
    if (is_cut()) return fprintf(stderr, "ssh: connect to host %s port 22: Network is unreachable\n", words[at]), 255;
    const char *line = at + 1 < count ? words[at + 1] : NULL;
    int status = 0, terminal = -1;
    struct winsize size = {24, 80, 0, 0};
    ioctl(0, TIOCGWINSZ, &size);
    pid_t child = line ? fork() : forkpty(&terminal, NULL, NULL, &size);
    if (!child) go(line, !line);
    if (!line && !tcgetattr(0, &before)) {
        struct termios plain = before;
        cfmakeraw(&plain);
        raw = !tcsetattr(0, TCSANOW, &plain);
    }
    if (line) {
        // It has these from here on, and the other end has to notice when it's gone.
        close(0);
        close(1);
    }
    for (;;) {
        if (is_cut()) return leave(child, "Connection closed by remote host");
        if (line) {
            if (waitpid(child, &status, WNOHANG) == child) return code(status);
            usleep(5000);
            continue;
        }
        fd_set from;
        FD_ZERO(&from);
        FD_SET(0, &from);
        FD_SET(terminal, &from);
        struct timeval moment = {0, 20000};
        if (select(terminal + 1, &from, NULL, NULL, &moment) <= 0) continue;
        char bytes[4096];
        if (FD_ISSET(0, &from)) {
            ssize_t size = read(0, bytes, sizeof bytes);
            if (size <= 0) return leave(child, "");
            write(terminal, bytes, size);
        }
        if (FD_ISSET(terminal, &from)) {
            ssize_t size = read(terminal, bytes, sizeof bytes);
            if (size <= 0) break;
            write(1, bytes, size);
        }
    }
    waitpid(child, &status, 0);
    if (raw) tcsetattr(0, TCSANOW, &before);
    return code(status);
}
