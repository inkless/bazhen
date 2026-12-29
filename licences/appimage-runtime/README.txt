The first part of Bazhen's AppImage is the AppImage project's runtime, release 20251108, unchanged. It
mounts the rest of the file and starts what is in it. No other part of Bazhen is linked to it.

It is made from the sources at https://github.com/AppImage/type2-runtime/tree/20251108, which say how
to build it, also with another libfuse: libfuse is under the LGPL. They fetch these, whose licences lie
beside this file:

- libfuse 3.15.0: https://github.com/libfuse/libfuse/releases/tag/fuse-3.15.0, with a change of the
  runtime's own in its patches/libfuse
- squashfuse 0.5.2: https://github.com/vasi/squashfuse/tree/0.5.2
- zstd, zlib, mimalloc and musl, as Alpine Linux 3.21 has them

To put another runtime in an AppImage: `--appimage-offset` says where this one ends.
