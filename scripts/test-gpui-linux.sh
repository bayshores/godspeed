#!/usr/bin/env bash
# The gpui app's tests in the Linux container of CI and of a release. The container's own user is
# root, whom no file permission stops, so a test of a folder that cannot be written would see it
# written. The tests run as an ordinary user, as they do on a learner's computer.
set -euo pipefail
useradd --create-home learner
chown -R learner "$PWD" "$HOME"
# Only root may make the folder that the X server puts its socket in.
install -d -m 1777 /tmp/.X11-unix
runuser -u learner -- xvfb-run -a cargo test -p gs-app
