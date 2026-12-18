# Local TigerVNC server for the ignored VNC integration test (vnc::integration).
#   docker build -t nightprowl-vnc src-tauri/tests/vnc
#   docker run --rm -d --network nightprowl-test -p 127.0.0.1:5901-5903:5901-5903 --name nightprowl-vnc nightprowl-vnc
# On the same network as the OpenSSH container (tests/sshd/Dockerfile), the SSH tunnel
# test reaches display :2 as nightprowl-vnc:5902 from inside it.
#   cd src-tauri && cargo test -- --ignored vnc::integration
# Display :1 (port 5901) offers VeNCrypt X509Vnc only, with a self-signed certificate,
# so it covers TLS, the certificate prompt and pinning. Display :2 (port 5902) offers
# plain VncAuth only, for the "Allow unencrypted" (Legacy) path. Display :3 (port 5903)
# offers VeNCrypt with anonymous TLS only (TLSVnc) plus VncAuth, TigerVNC's usual setup:
# refused under Modern, and retried as plain VncAuth under Legacy.
# Test-only password: "nightprowl". Never expose these ports.
FROM debian:trixie-slim
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      tigervnc-standalone-server tigervnc-tools openssl xterm \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /vnc \
 && echo nightprowl | vncpasswd -f > /vnc/passwd \
 && chmod 600 /vnc/passwd \
 && openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
      -subj "/CN=nightprowl-vnc" -keyout /vnc/key.pem -out /vnc/cert.pem
EXPOSE 5901 5902 5903
CMD ["sh", "-c", "\
  Xvnc :1 -geometry 1024x768 -depth 24 -rfbauth /vnc/passwd -SecurityTypes X509Vnc \
       -X509Cert /vnc/cert.pem -X509Key /vnc/key.pem -localhost no -AcceptSetDesktopSize & \
  Xvnc :2 -geometry 800x600 -depth 24 -rfbauth /vnc/passwd -SecurityTypes VncAuth -localhost no & \
  Xvnc :3 -geometry 800x600 -depth 24 -rfbauth /vnc/passwd -SecurityTypes TLSVnc,VncAuth -localhost no & \
  sleep 1; DISPLAY=:1 xterm & DISPLAY=:2 xterm & DISPLAY=:3 xterm & wait"]
