# Local OpenSSH server (with SFTP) for the ignored integration tests
# (session::integration, sftp::integration).
#   docker build -t nightprowl-sshd src-tauri/tests/sshd
#   docker run --rm -d -p 127.0.0.1:2222:22 --name nightprowl-sshd nightprowl-sshd
#   cd src-tauri && cargo test -- --ignored integration
# Test-only credentials: user "nightprowl", password "nightprowl". Never expose this port.
FROM alpine:3.23
RUN apk add --no-cache openssh-server openssh-sftp-server \
 && ssh-keygen -A \
 && adduser -D -s /bin/sh nightprowl \
 && echo "nightprowl:nightprowl" | chpasswd \
 && printf 'PasswordAuthentication yes\nKbdInteractiveAuthentication no\nPermitRootLogin no\n' > /etc/ssh/sshd_config.d/test.conf
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
