// The parent holds one program-side descriptor open for the whole time.
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/event.h>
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
static int master, slave;
static pid_t spawn(const char *source) {
    master = open("/dev/ptmx", O_RDWR | O_NOCTTY | O_CLOEXEC | O_NONBLOCK);
    grantpt(master); unlockpt(master);
    slave = open(ptsname(master), O_RDWR | O_NOCTTY | O_CLOEXEC);
    pid_t child = fork();
    if (child == 0) {
        dup2(slave, 0); dup2(slave, 1); dup2(slave, 2);
        setsid(); ioctl(0, TIOCSCTTY, 0);
        execl("/bin/sh", "sh", "-c", source, (char *)0); _exit(127);
    }
    return child;
}
static int gone(pid_t child, double limit) {
    int status; double end = now() + limit;
    do { if (waitpid(child, &status, WNOHANG) == child) return 1; usleep(500); } while (now() < end);
    return 0;
}

static void events(const char *source, int count) {
    int ends = 0, whole = 0; double longest = 0; int want = -1;
    for (int i = 0; i < count; i++) {
        pid_t child = spawn(source);
        double start = now(); int total = 0, ended = 0; char buffer[8192];
        int queue = kqueue(); struct kevent change, event;
        EV_SET(&change, master, EVFILT_READ, EV_ADD | EV_CLEAR, 0, 0, 0);
        kevent(queue, &change, 1, 0, 0, 0);
        for (;;) {
            ssize_t n = read(master, buffer, sizeof buffer);
            if (n > 0) { total += n; continue; }
            if (n == 0) { ended = 1; break; }
            struct timespec limit = {2, 0};
            if (kevent(queue, 0, 0, &event, 1, &limit) == 0) break;
        }
        if (want < 0) want = total;
        ends += ended; whole += total == want;
        if (now() - start > longest) longest = now() - start;
        close(queue); close(slave); close(master); gone(child, 2000);
    }
    printf("events: '%s': end of file %d of %d, same %d bytes %d times, longest %.1f ms\n", source, ends, count, want, whole, longest); fflush(stdout);
}

int main(void) {
    events("echo hello", 300);
    events("head -c 20000 /dev/zero", 50);
    events("(trap '' HUP; sleep 0.2; echo late) & echo now", 10);
    events("(trap '' HUP; sleep 0.2; echo late) & exec 0<&- 1<&- 2<&-", 10);

    char buffer[8192];
    const char *names[] = {"nothing", "tcflush", "close held", "read"};
    for (int how = 0; how < 4; how++) {
        pid_t child = spawn("echo hello; exec sleep 30");
        usleep(100000);
        kill(-child, SIGKILL);
        int before = gone(child, 1500);
        double start = now();
        if (how == 1) printf("tcflush %d ", tcflush(slave, TCOFLUSH));
        if (how == 2) close(slave);
        if (how == 3) read(master, buffer, sizeof buffer);
        int after = before || gone(child, 3000);
        printf("killed with unread output, %s: gone before %d, gone after %d in %.1f ms\n", names[how], before, after, now() - start); fflush(stdout);
        if (how != 2) close(slave);
        close(master); if (!after) printf("  after closing the master: %d\n", gone(child, 3000));
    }
    // Exit on its own, unread for a while, then killed.
    pid_t child = spawn("echo hello");
    usleep(300000);
    printf("exited alone, unread: gone %d, ", gone(child, 1000));
    kill(-child, SIGKILL); printf("group kill errno %d, ", errno);
    kill(child, SIGKILL); printf("gone after SIGKILL %d, ", gone(child, 1000));
    tcflush(slave, TCOFLUSH); printf("after tcflush %d\n", gone(child, 1000));
    close(slave); close(master);
    // Is the output readable when the exit has been seen?
    child = spawn("echo hello");
    usleep(300000);
    int total = read(master, buffer, 3); total += read(master, buffer, 100);
    printf("read %d bytes, gone %d, ", total, gone(child, 1000));
    ssize_t n = read(master, buffer, 10); printf("then read %zd errno %d\n", n, errno);
    return 0;
}
