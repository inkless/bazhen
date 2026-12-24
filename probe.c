#include <errno.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

/* Forks one child at a time for RUN seconds. Parent and child both put the child in a group of its
 * own. A child whose call fails goes on once it leads its own group, and otherwise yields and calls
 * again until LIMIT seconds have passed. */

#define RUN 60
#define LIMIT 1.0
#define SHOWN 40
#define ERRNOS 128

struct said {
    int first_err; /* 0: the first call worked */
    int last_err;
    int tries;
    int how; /* 0: first call, 1: already led, 2: a later call worked, 3: gave up */
    pid_t pid, at_first, at_last;
    double took;
};

static const char *const HOW[] = {"first call", "already led its group", "a later call worked",
                                  "gave up"};

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

static struct said leave(void) {
    struct said said;
    memset(&said, 0, sizeof said);
    said.pid = getpid();
    said.tries = 1;
    if (setpgid(0, 0) != 0) {
        double start = now();
        said.first_err = said.last_err = errno;
        said.at_first = getpgrp();
        for (;;) {
            if (getpgrp() == said.pid) {
                said.how = 1;
                break;
            }
            if (now() - start >= LIMIT) {
                said.how = 3;
                break;
            }
            sched_yield();
            said.tries++;
            if (setpgid(0, 0) == 0) {
                said.how = 2;
                break;
            }
            said.last_err = errno;
        }
        said.took = now() - start;
    }
    said.at_last = getpgrp();
    return said;
}

int main(void) {
    long forks = 0, failed = 0, how[4] = {0}, unread = 0, neither = 0, still_old = 0;
    long child_errno[ERRNOS] = {0}, parent_errno[ERRNOS] = {0};
    double longest = 0, end = now() + RUN;
    pid_t old = getpgrp();
    int most_tries = 0, shown = 0;
    printf("probe: pid %d, group %d, session %d\n", getpid(), old, getsid(0));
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
        parent_errno[parent < ERRNOS ? parent : ERRNOS - 1]++;
        if (got != (ssize_t)sizeof said) {
            unread++;
            continue;
        }
        if (said.at_last == old)
            still_old++;
        else if (said.at_last != said.pid)
            neither++;
        how[said.how]++;
        if (said.first_err == 0)
            continue;
        failed++;
        child_errno[said.first_err < ERRNOS ? said.first_err : ERRNOS - 1]++;
        if (said.at_first != said.pid && said.at_first != old)
            printf("fork %ld: in neither group at the failure: %d\n", forks, said.at_first);
        if (said.how != 3 && said.took > longest)
            longest = said.took;
        if (said.tries > most_tries)
            most_tries = said.tries;
        if (shown++ < SHOWN)
            printf("fork %ld: %s; pid %d, group %d then %d; %s after %d calls, %.1f us; last "
                   "error %d; the parent's: %d\n",
                   forks, strerror(said.first_err), said.pid, said.at_first, said.at_last,
                   HOW[said.how], said.tries, said.took * 1e6, said.last_err, parent);
    }
    printf("forks %ld; no answer %ld; copies whose first call failed %ld\n", forks, unread, failed);
    for (int i = 0; i < 4; i++)
        printf("%s: %ld\n", HOW[i], how[i]);
    printf("ended in the old group %ld; in neither group %ld\n", still_old, neither);
    printf("longest time to its own group after a failure %.1f us; most calls %d\n", longest * 1e6,
           most_tries);
    for (int i = 1; i < ERRNOS; i++) {
        if (child_errno[i] != 0)
            printf("the copy's first call: %s (%d): %ld\n", strerror(i), i, child_errno[i]);
        if (parent_errno[i] != 0)
            printf("the parent's call: %s (%d): %ld\n", strerror(i), i, parent_errno[i]);
    }
    return 0;
}
