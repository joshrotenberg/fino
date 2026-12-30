// What does macOS do with terminal output nobody has read when the program exits?
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

struct result { int read, last, sig; double exited; };

// keep: hold the program side open in the parent. ctty: make it the
// controlling terminal. Read `delay` ms after the start.
static struct result trial(int keep, int ctty, int delay, int bytes, int helper) {
    struct result r = {0, 0, 0, -1};
    int master = open("/dev/ptmx", O_RDWR | O_NOCTTY | O_CLOEXEC | O_NONBLOCK);
    grantpt(master);
    unlockpt(master);
    int slave = open(ptsname(master), O_RDWR | O_NOCTTY | O_CLOEXEC);
    if (master < 0 || slave < 0) { perror("open"); exit(1); }
    double start = now();
    pid_t child = fork();
    if (child == 0) {
        setsid();
        if (ctty) ioctl(slave, TIOCSCTTY, 0);
        dup2(slave, 0); dup2(slave, 1); dup2(slave, 2);
        close(slave); close(master);
        if (helper && fork() == 0) { signal(SIGHUP, SIG_IGN); usleep(50000); write(1, "late", 4); _exit(0); }
        char *data = malloc(bytes);
        memset(data, 'x', bytes);
        for (int done = 0; done < bytes;) {
            ssize_t n = write(1, data + done, bytes - done);
            if (n <= 0) _exit(9);
            done += n;
        }
        _exit(0);
    }
    if (!keep) { close(slave); slave = -1; }
    char buffer[8192];
    int reaped = 0, status = 0;
    double limit = start + delay + 1500, ended = 0;
    while (now() < limit) {
        if (!reaped && waitpid(child, &status, WNOHANG) == child) {
            reaped = 1;
            r.exited = now() - start;
            r.sig = status;
        }
        if (now() - start >= delay) {
            ssize_t n = read(master, buffer, sizeof buffer);
            if (n > 0) { r.read += n; continue; }
            if (n == 0) { r.last = 0; if (reaped) break; }
            if (n < 0) { r.last = errno; if (errno != EAGAIN && reaped) break; }
            // Empty after the end: give up the held side, or stop.
            if (reaped && n < 0) {
                if (slave >= 0) { close(slave); slave = -1; }
                else if (!ended) ended = now();
                else if (now() - ended > 100) break;
            }
        }
        usleep(200);
    }
    if (!reaped) { kill(child, SIGKILL); close(master); if (slave >= 0) close(slave); waitpid(child, &status, 0); return r; }
    if (slave >= 0) close(slave);
    close(master);
    return r;
}

int main(void) {
    int delays[] = {0, 5, 50, 700}, sizes[] = {7, 900, 3000, 20000};
    printf("keep ctty helper delay bytes | complete none partial | not-exited max-exit-ms statuses last\n");
    for (int helper = 0; helper < 2; helper++)
    for (int keep = 0; keep < 2; keep++)
    for (int ctty = 1; ctty >= 0; ctty--)
    for (int s = 0; s < 4; s++)
    for (int d = 0; d < 4; d++) {
        if (helper && (s != 0 || d == 1)) continue;
        int trials = delays[d] >= 700 ? 3 : 25, full = 0, none = 0, some = 0, stuck = 0, bad = 0, last = 0;
        double longest = 0;
        for (int i = 0; i < trials; i++) {
            struct result r = trial(keep, ctty, delays[d], sizes[s], helper);
            int want = sizes[s] + (helper ? 4 : 0);
            if (r.read == want) full++; else if (r.read == 0) none++; else some++;
            if (r.exited < 0) stuck++;
            if (r.exited > longest) longest = r.exited;
            if (r.sig) bad = r.sig;
            last = r.last;
        }
        printf("%d %d %d %4d %6d | %3d %3d %3d | %3d %8.1f %d %d\n", keep, ctty, helper, delays[d], sizes[s], full, none, some, stuck, longest, bad, last);
        fflush(stdout);
    }
}
