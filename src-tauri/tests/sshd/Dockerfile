# Local OpenSSH server (with SFTP) for the ignored integration tests
# (session::integration, sftp::integration).
#   docker build -t nightprowl-sshd src-tauri/tests/sshd
#   docker network create nightprowl-test
#   docker run --rm -d --network nightprowl-test -p 127.0.0.1:2222:22 --name nightprowl-sshd nightprowl-sshd
# (The network lets the VNC-over-SSH test reach the VNC container from here; see
# tests/vnc/Dockerfile.)
#   cd src-tauri && cargo test -- --ignored integration
# The Legacy-profile test also needs a second container limited to old algorithms
# (in Git Bash, prefix with MSYS_NO_PATHCONV=1):
#   docker run --rm -d -p 127.0.0.1:2223:22 --name nightprowl-sshd-legacy nightprowl-sshd \
#     /usr/sbin/sshd -D -e -o KexAlgorithms=diffie-hellman-group14-sha1 -o Ciphers=aes128-cbc \
#     -o MACs=hmac-sha1 -o HostKeyAlgorithms=ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa
# AllowTcpForwarding: the jump-host test reaches this server's own sshd through itself.
# Test-only credentials: user "nightprowl", password "nightprowl". Never expose this port.
FROM alpine:3.23
# xauth and xwininfo: the X11 forwarding test. xeyes, xclock, xterm (with a
# font): visible windows for trying X11 forwarding by hand, e.g. run `xeyes &`
# in a Nightprowl tab with X11 forwarding on.
RUN apk add --no-cache openssh-server openssh-sftp-server xauth xwininfo \
    xeyes xclock xterm font-misc-misc \
 && ssh-keygen -A \
 && adduser -D -s /bin/sh nightprowl \
 && echo "nightprowl:nightprowl" | chpasswd \
 && printf 'PasswordAuthentication yes\nKbdInteractiveAuthentication no\nPermitRootLogin no\nX11Forwarding yes\nAllowTcpForwarding yes\n' > /etc/ssh/sshd_config.d/test.conf
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
