// Fino's order: the exec has happened before the parent closes its copies and
// reads. Read, then poll at an interval. After an end of file, look again.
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

enum { CLOSED, HELD, BARRIER };

static void loop(const char *name, char **argv, int mode, int pause_us, int skip_first, int count) {
    int lost = 0, late = 0, printed = 0; double longest = 0;
    for (int i = 0; i < count; i++) {
        int master, slave, status = -1, total = 0, ready[2]; char buffer[8192];
        master = open("/dev/ptmx", O_RDWR | O_NOCTTY | O_CLOEXEC | O_NONBLOCK);
        grantpt(master); unlockpt(master);
        slave = open(ptsname(master), O_RDWR | O_NOCTTY | O_CLOEXEC);
        struct winsize size = {.ws_row = 30, .ws_col = 100};
        ioctl(slave, TIOCSWINSZ, &size);
        pipe(ready); fcntl(ready[1], F_SETFD, FD_CLOEXEC); fcntl(ready[0], F_SETFD, FD_CLOEXEC);
        pid_t child = fork();
        if (child == 0) {
            dup2(slave, 0); dup2(slave, 1); dup2(slave, 2);
            setsid(); ioctl(0, TIOCSCTTY, 0);
            execvp(argv[0], argv); _exit(127);
        }
        close(ready[1]); read(ready[0], buffer, 1); close(ready[0]);
        double start = now(), first_eof = 0;
        if (mode == CLOSED) close(slave);
        int reaped = 0, before = 0;
        if (skip_first) usleep(pause_us);
        for (;;) {
            // The state just before the read decides what an end means.
            if (!reaped && mode != CLOSED && waitpid(child, &status, WNOHANG) == child) reaped = 1;
            ssize_t n = read(master, buffer, sizeof buffer);
            if (n > 0) { total += n; continue; }
            if (n == 0 || errno != EAGAIN) { first_eof = now() - start; break; }
            if (reaped) break;
            usleep(pause_us);
        }
        before = total;
        if (!total) {
            double limit = now() + 30;
            while (now() < limit) {
                ssize_t n = read(master, buffer, sizeof buffer);
                if (n > 0) total += n;
                usleep(500);
            }
            lost++;
            if (total) late++;
            if (printed++ < 3) printf("  lost: end of file at %.2f ms, later bytes %d\n", first_eof, total);
        }
        if (!reaped) waitpid(child, &status, 0);
        double end = now() - start;
        if (end > longest) longest = end;
        if (mode != CLOSED) close(slave);
        close(master);
    }
    printf("%-8s %-7s pause %5d us first-read %d: %4d of %d lost, %d of them came later, longest %.1f ms\n", name,
        mode == CLOSED ? "closed" : "held", pause_us, !skip_first, lost, count, late, longest);
    fflush(stdout);
}

int main(int argc, char **argv) {
    int count = argc > 1 ? atoi(argv[1]) : 1000;
    char *stty[] = {"stty", "size", 0}, *echo[] = {"/bin/echo", "30 100", 0};
    int pauses[] = {200, 1000, 2000, 3000, 5000, 8000};
    for (int mode = CLOSED; mode <= HELD; mode++)
        for (int p = 0; p < 6; p++)
            for (int skip = 0; skip < 2; skip++)
                loop("stty", stty, mode, pauses[p], skip, count);
    loop("echo", echo, CLOSED, 5000, 0, count);
    loop("echo", echo, HELD, 5000, 0, count);
}
