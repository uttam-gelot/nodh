# AWS Emulator (https://docs.aws.amazon.com/emulator/) with a plain HTTP port in front.
#
# AWS publishes the Linux package and no image. The emulator speaks HTTPS only, with a
# certificate it makes at each start, and nodh trusts public certificate authorities only.
# socat removes the TLS layer and forwards the bytes as they are, so the emulator still
# checks every request signature.
FROM public.ecr.aws/amazonlinux/amazonlinux:2023-minimal

RUN dnf install -y --setopt=install_weak_deps=0 socat gnupg2-minimal > /dev/null && dnf clean all

# The fingerprint is the one AWS prints in "Getting started on Linux".
RUN set -eu; \
    url="https://downloads.aws.com"; \
    rpm="aws-emulator-$(uname -m).rpm"; \
    cd /tmp; \
    curl -fsSO "$url/aws-emulator/packages/aws-emulator/LTS/latest/$rpm"; \
    curl -fsSO "$url/aws-emulator/packages/aws-emulator/LTS/latest/$rpm.sig"; \
    curl -fsSO "$url/keys/gpg/current.asc"; \
    gpg --batch --quiet --dearmor -o key.gpg current.asc; \
    gpg --batch --no-autostart --no-default-keyring --keyring ./key.gpg \
      --status-fd 1 --verify "$rpm.sig" "$rpm" > status; \
    grep -q "^\[GNUPG:\] VALIDSIG .*98BCF336A3BE53B734E967C52E5BF49BD940F624" status; \
    rpm -i "$rpm"; \
    rm -rf /tmp/*; \
    mkdir /home/emulator; chown 1000 /home/emulator

COPY start.sh /usr/local/bin/start.sh
USER 1000
ENV HOME=/home/emulator EMULATOR_TELEMETRY=off
ENTRYPOINT ["bash", "/usr/local/bin/start.sh"]
