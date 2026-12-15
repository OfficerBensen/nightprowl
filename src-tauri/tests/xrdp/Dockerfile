# Local xrdp server for the ignored RDP integration test (rdp::integration).
#   docker build -t nightprowl-xrdp src-tauri/tests/xrdp
#   docker run --rm -d -p 127.0.0.1:3390:3389 --name nightprowl-xrdp nightprowl-xrdp
#   cd src-tauri && cargo test -- --ignored rdp::integration
# xrdp offers TLS security only (no NLA), so this covers the TLS path and the
# certificate prompt; NLA needs a Windows host.
# Test-only credentials: user "nightprowl", password "nightprowl". Never expose this port.
FROM debian:trixie-slim
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      xrdp xorgxrdp xterm dbus-x11 ssl-cert \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -m -s /bin/bash nightprowl \
 && echo "nightprowl:nightprowl" | chpasswd \
 && adduser xrdp ssl-cert \
 && printf '#!/bin/sh\nexec xterm -maximized\n' > /etc/xrdp/startwm.sh \
 && chmod +x /etc/xrdp/startwm.sh
EXPOSE 3389
CMD ["sh", "-c", "xrdp-sesman && exec xrdp --nodaemon"]
