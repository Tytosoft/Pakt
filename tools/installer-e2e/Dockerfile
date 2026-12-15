# Fresh Debian/Ubuntu with systemd for tools/installer-e2e.sh (base via --build-arg BASE, default debian:13).
# Only what a minimal server brings along; the installer installs everything else itself. In addition expect (with
# tcl): in the cases with a terminal it operates the loader through a pseudo terminal (terminal.exp); the installer
# itself uses neither expect nor tcl, so the system is "fresh plus expect".
ARG BASE=debian:13
FROM ${BASE}
ENV container=docker
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends systemd systemd-sysv iproute2 curl ca-certificates expect \
 && apt-get clean && rm -rf /var/lib/apt/lists/*
# The container runs --privileged and sees the host's terminals (/dev/tty0, /dev/tty1 …): without masking,
# getty@tty1 would start an agetty there and take over the console VT1 of the development machine. The container does
# not load kernel modules. Without "|| true": if masking fails, the build fails.
RUN systemctl mask getty@tty1.service getty.target console-getty.service systemd-modules-load.service
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
