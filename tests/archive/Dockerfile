# A computer that has never seen a checkout: a stock system, a plain user, a release's archive and
# the script that tries it. `make test-archive` builds it for each system it tries.
ARG SYSTEM
FROM ${SYSTEM}
RUN useradd --create-home person && touch /etc/bazhen-disposable-host
COPY try.sh /
COPY *.tar.gz /archive/
