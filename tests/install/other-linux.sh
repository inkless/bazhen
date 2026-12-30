#!/bin/sh
# Has the install script refuse two real systems that no release runs on, each in a container with no
# network: one without glibc, and one whose glibc is too old.
set -eu
cd "$(dirname "$0")/../.."

refuses() {
  said=$(docker run --rm -i --network none --user 1000 --env HOME=/tmp "$1" sh <install/install.sh 2>&1) && {
    echo "FAILED: on $1 it went on: $said" >&2
    exit 1
  }
  case $said in
    *"$2"*) echo "ok: $1: $said" ;;
    *)
      echo "FAILED: on $1 it doesn't say '$2': $said" >&2
      exit 1
      ;;
  esac
}
refuses docker.io/library/alpine:3.22 "needs a Linux with glibc"
refuses docker.io/library/debian:11 "This system has glibc 2.31."
