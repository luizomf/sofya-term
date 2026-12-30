// Stands for ssh, by its name, where a machine is a folder: `$FAR/box` is the one that `box` names, with a `home` and a
// `state`. With a line it runs that there, and with none a shell, in a terminal of its own, as ssh does. While there's a
// `cut` in the folder of the machine there's no way to it, and what was open ends as when a network goes. While there's a `slow`,
// a file goes there and no further than its first bytes. While there's a `denied`, it lets nobody in, and writes a line in `asked` for each who tried.
// All of them have the ports of this one: with `-W` it goes to one, or says that nobody has it, as ssh does. Tests of the app put it before the
// real one: see tabs/far.rs.
#include <netdb.h>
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

static int has(const char *name) {
    char path[1100];
    snprintf(path, sizeof path, "%s/%s", far, name);
    return access(path, F_OK) == 0;
}

static int is_cut(void) { return has("cut"); }

static void go(char *line, int has_terminal) {
    // None of them has the Sofya that whoever runs this may have in the Applications of this Mac.
    for (char *app = line; app && (app = strstr(app, ":/Applications/"));) app[1] = '-';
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
    char *run[] = {"sh", line ? "-c" : NULL, line, NULL};
    execve("/bin/sh", run, environment);
    _exit(255);
}

static int send_all(int to, const char *bytes, ssize_t size) {
    for (ssize_t sent = 0; size > 0; bytes += sent, size -= sent)
        if ((sent = write(to, bytes, size)) <= 0) return 0;
    return 1;
}

// A command goes on when a link is cut, and only its pipes say so. A terminal ends with it.
static int leave(pid_t child, const char *said) {
    if (raw) tcsetattr(0, TCSANOW, &before);
    if (child) kill(child, SIGKILL);
    fprintf(stderr, "%s\n", said);
    return 255;
}

// To `localhost:80`, as by a connection that others share.
static int visit(char *place) {
    char *port = strrchr(place, ':'), bytes[65536];
    *port++ = 0;
    struct addrinfo wanted = {.ai_socktype = SOCK_STREAM}, *found = NULL;
    getaddrinfo(place, port, &wanted, &found);
    int to = -1;
    for (; found && to < 0; found = found->ai_next) {
        to = socket(found->ai_family, SOCK_STREAM, 0);
        if (connect(to, found->ai_addr, found->ai_addrlen)) close(to), to = -1;
    }
    if (to < 0) return fprintf(stderr, "Stdio forwarding request failed: Session open refused by peer\n"), 255;
    fprintf(stderr, "debug1: mux_client_request_stdio_fwd: master session id: 3\n");
    for (int speaks = 1;;) {
        fd_set ready;
        FD_ZERO(&ready);
        if (speaks) FD_SET(0, &ready);
        FD_SET(to, &ready);
        if (select(to + 1, &ready, NULL, NULL, NULL) <= 0) return 255;
        if (FD_ISSET(0, &ready)) {
            ssize_t size = read(0, bytes, sizeof bytes);
            if (size <= 0) shutdown(to, SHUT_WR), speaks = 0;
            else if (!send_all(to, bytes, size)) return 255;
        }
        if (FD_ISSET(to, &ready)) {
            ssize_t size = read(to, bytes, sizeof bytes);
            if (size <= 0 || !send_all(1, bytes, size)) return 0;
        }
    }
}

static int code(int status) { return WIFEXITED(status) ? WEXITSTATUS(status) : 255; }

int main(int count, char **words) {
    int at = 1;
    char *place = NULL;
    for (; at < count && words[at][0] == '-'; at++) {
        if (!strcmp(words[at], "--")) { at++; break; }
        if (!strcmp(words[at], "-W")) place = words[at + 1];
        if (strchr("BbcDEeFIiJLlmOopQRSWw", words[at][1]) && !words[at][2]) at++;
    }
    if (at >= count) return 255;
    snprintf(far, sizeof far, "%s/%s", getenv("FAR"), words[at]);
    if (access(far, F_OK)) return fprintf(stderr, "ssh: Could not resolve hostname %s\n", words[at]), 255;
    if (has("denied")) {
        char asked[1100];
        snprintf(asked, sizeof asked, "%s/asked", far);
        FILE *count = fopen(asked, "a");
        if (count) fputs("\n", count), fclose(count);
        return fprintf(stderr, "me@%s: Permission denied (publickey).\n", words[at]), 255;
    }
    if (is_cut()) return fprintf(stderr, "ssh: connect to host %s port 22: Network is unreachable\n", words[at]), 255;
    if (place) return visit(place);
    char *line = at + 1 < count ? words[at + 1] : NULL;
    // Of the far end: where what's typed goes, and where what it prints comes from.
    int status = 0, to = -1, from = -1, in[2], out[2];
    struct winsize size = {24, 80, 0, 0};
    ioctl(0, TIOCGWINSZ, &size);
    pid_t child;
    if (line) {
        if (pipe(in) || pipe(out)) return 255;
        child = fork();
        if (!child) {
            dup2(in[0], 0);
            dup2(out[1], 1);
            for (int pipe = 0; pipe < 2; pipe++) close(in[pipe]), close(out[pipe]);
            go(line, 0);
        }
        close(in[0]);
        close(out[1]);
        to = in[1];
        from = out[0];
    } else {
        child = forkpty(&from, NULL, NULL, &size);
        if (!child) go(NULL, 1);
        to = from;
        if (!tcgetattr(0, &before)) {
            struct termios plain = before;
            cfmakeraw(&plain);
            raw = !tcsetattr(0, TCSANOW, &plain);
        }
    }
    signal(SIGPIPE, SIG_IGN);
    // Enough for the line before a file, and not for the smallest of the tests.
    int has_files = line && strstr(line, "--files"), first = 40;
    for (int types = 1, hears = 1;;) {
        // It said all that it had to, and may still listen.
        if (!hears && waitpid(child, &status, WNOHANG) == child) return code(status);
        if (is_cut() || has("denied")) return leave(line ? 0 : child, "Connection closed by remote host");
        fd_set ready;
        FD_ZERO(&ready);
        int is_slow = has_files && has("slow");
        if (types && !(is_slow && !first)) FD_SET(0, &ready);
        if (hears) FD_SET(from, &ready);
        struct timeval moment = {0, 5000};
        if (select(from + 1, &ready, NULL, NULL, &moment) <= 0) continue;
        char bytes[65536];
        if (FD_ISSET(0, &ready)) {
            ssize_t size = read(0, bytes, is_slow ? (size_t)first : sizeof bytes);
            first -= size > 0 && size < first ? size : first;
            if (size > 0) {
                if (!send_all(to, bytes, size) && !line) break;
            } else if (line) {
                close(to);
                types = 0;
            } else {
                return leave(child, "");
            }
        }
        if (FD_ISSET(from, &ready)) {
            ssize_t size = read(from, bytes, sizeof bytes);
            if (size <= 0 && !line) break;
            hears = size > 0;
            // Whoever read it has left, and the other end hears of it by its pipe.
            if (hears && !send_all(1, bytes, size)) return leave(line ? 0 : child, "");
        }
    }
    waitpid(child, &status, 0);
    if (raw) tcsetattr(0, TCSANOW, &before);
    return code(status);
}
