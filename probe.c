#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

/* Forks one child at a time for SECONDS. Parent and child both put the child in a group of its
 * own, then the child opens /dev/null and points its stdio at it. Counts each call's failures. */

#define SECONDS 60
#define SHOWN 20

struct said {
    int call; /* 0: none failed */
    int err;
    pid_t pid, group, session;
};

static const char *const CALLS[] = {"none",       "setpgid",     "open /dev/null",
                                    "dup2 stdin", "dup2 stdout", "dup2 stderr"};

static struct said leave(void) {
    struct said said = {0, 0, 0, 0, 0};
    int null = -1;
    if (setpgid(0, 0) != 0)
        said.call = 1;
    else if ((null = open("/dev/null", O_RDWR | O_CLOEXEC)) < 0)
        said.call = 2;
    else if (dup2(null, 0) < 0)
        said.call = 3;
    else if (dup2(null, 1) < 0)
        said.call = 4;
    else if (dup2(null, 2) < 0)
        said.call = 5;
    if (said.call != 0)
        said.err = errno;
    said.pid = getpid();
    said.group = getpgrp();
    said.session = getsid(0);
    return said;
}

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

int main(void) {
    long forks = 0, failed[6] = {0}, parent_failed = 0, unread = 0, outside = 0;
    int shown = 0;
    double end = now() + SECONDS;
    printf("probe: pid %d, group %d, session %d\n", getpid(), getpgrp(), getsid(0));
    while (now() < end) {
        int ends[2];
        if (pipe(ends) != 0) {
            perror("pipe");
            return 1;
        }
        fflush(stdout);
        pid_t child = fork();
        if (child < 0) {
            perror("fork");
            return 1;
        }
        if (child == 0) {
            close(ends[0]);
            struct said said = leave();
            ssize_t wrote = write(ends[1], &said, sizeof said);
            _exit(wrote == (ssize_t)sizeof said ? 0 : 1);
        }
        int parent = setpgid(child, child) == 0 ? 0 : errno;
        close(ends[1]);
        struct said said;
        ssize_t got = read(ends[0], &said, sizeof said);
        close(ends[0]);
        while (waitpid(child, NULL, 0) < 0 && errno == EINTR) {
        }
        forks++;
        if (parent != 0)
            parent_failed++;
        if (got != (ssize_t)sizeof said) {
            unread++;
            continue;
        }
        failed[said.call]++;
        if (said.group != said.pid)
            outside++;
        if (said.call != 0 && shown++ < SHOWN)
            printf("fork %ld: %s: %s (%d); pid %d, group %d, session %d; the parent's setpgid: %s\n",
                   forks, CALLS[said.call], strerror(said.err), said.err, said.pid, said.group,
                   said.session, parent == 0 ? "ok" : strerror(parent));
    }
    printf("forks %ld; parent's setpgid failed %ld; no answer %ld; not in own group %ld\n", forks,
           parent_failed, unread, outside);
    for (int call = 1; call < 6; call++)
        printf("%s failed %ld\n", CALLS[call], failed[call]);
    return 0;
}
