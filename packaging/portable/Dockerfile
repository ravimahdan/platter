# An old system to build on, so that the program also runs on old systems: it
# needs at least the glibc of the computer it was built on. AlmaLinux 8 has
# 2.28, from 2018, and gets security fixes until 2029.
FROM almalinux:8
RUN dnf -y install gcc make rpm-build tar xz file diffutils findutils && dnf clean all
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup.sh \
    && CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup sh /tmp/rustup.sh -y --profile minimal --default-toolchain 1.96 \
    && rm /tmp/rustup.sh && chmod -R a+rX /opt
ENV PATH=/opt/cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin RUSTUP_HOME=/opt/rustup
