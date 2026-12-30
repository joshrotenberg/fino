// How often is the output of `stty size` lost when it is read at once?
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

static int spawn(int *master, int *slave, char **argv) {
    *master = open("/dev/ptmx", O_RDWR | O_NOCTTY | O_CLOEXEC | O_NONBLOCK);
    grantpt(*master); unlockpt(*master);
    *slave = open(ptsname(*master), O_RDWR | O_NOCTTY | O_CLOEXEC);
    struct winsize size = {.ws_row = 30, .ws_col = 100};
    ioctl(*slave, TIOCSWINSZ, &size);
    pid_t child = fork();
    if (child == 0) {
        dup2(*slave, 0); dup2(*slave, 1); dup2(*slave, 2);
        setsid(); ioctl(0, TIOCSCTTY, 0);
        execvp(argv[0], argv); _exit(127);
    }
    return child;
}

static void loop(int keep, int count, int load) {
    pid_t busy[64];
    for (int i = 0; i < load; i++) if ((busy[i] = fork()) == 0) for (;;) {}
    char *argv[] = {"stty", "size", 0};
    int lost = 0; double longest = 0;
    for (int i = 0; i < count; i++) {
        int master, slave, status, total = 0;
        double start = now(), first = 0;
        pid_t child = spawn(&master, &slave, argv);
        if (!keep) close(slave);
        int reaped = 0; char buffer[8192];
        for (;;) {
            ssize_t n = read(master, buffer, sizeof buffer);
            if (!first) first = now() - start;
            if (n > 0) { total += n; continue; }
            if (n == 0 || (n < 0 && errno != EAGAIN)) break;
            if (keep && reaped) break;
            if (keep && waitpid(child, &status, WNOHANG) == child) { reaped = 1; continue; }
            usleep(1000);
        }
        double end = now() - start;
        if (!reaped) waitpid(child, &status, 0);
        if (keep) close(slave);
        close(master);
        if (total == 0) { if (lost++ < 5) printf("  lost: first read %.1f ms, end %.1f ms, status %d\n", first, end, status); }
        if (end > longest) longest = end;
    }
    for (int i = 0; i < load; i++) { kill(busy[i], SIGKILL); waitpid(busy[i], 0, 0); }
    printf("keep %d load %d: %d of %d lost, longest %.1f ms\n", keep, load, lost, count, longest);
    fflush(stdout);
}

// The program side stays open here. How long does an exit wait for a reader?
static void unread(int milliseconds) {
    int master, slave, status, total = 0; char buffer[64];
    char *argv[] = {"stty", "size", 0};
    double start = now(), exited = -1;
    pid_t child = spawn(&master, &slave, argv);
    while (now() - start < milliseconds) {
        if (exited < 0 && waitpid(child, &status, WNOHANG) == child) exited = now() - start;
        usleep(1000);
    }
    ssize_t n;
    while ((n = read(master, buffer, sizeof buffer)) > 0) total += n;
    double read_at = now() - start;
    if (exited < 0) { waitpid(child, &status, 0); printf("exit after read: %.1f ms, ", now() - start); }
    printf("held, read after %.0f ms: %d bytes, exited at %.1f ms\n", read_at, total, exited);
    close(slave); close(master); fflush(stdout);
}

int main(int argc, char **argv) {
    int count = argc > 1 ? atoi(argv[1]) : 1000;
    for (int load = 0; load <= 12; load += 12)
        for (int keep = 0; keep < 2; keep++) loop(keep, count, load);
    unread(1500); unread(5000); unread(15000);
}
