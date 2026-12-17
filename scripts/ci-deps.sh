#!/usr/bin/env bash
# The system libraries Ludrift builds against, on Ubuntu (GitHub's runners): the window (Wayland,
# X11, Vulkan, fonts), AVIF pictures (dav1d), trailers (GStreamer) and the sign-in window (WebKitGTK).
set -euo pipefail
sudo apt-get update -q
sudo apt-get install -y -q --no-install-recommends \
    pkg-config build-essential clang cmake \
    libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libx11-xcb-dev libwayland-dev \
    libvulkan-dev libfontconfig-dev libfreetype-dev libzstd-dev libssl-dev libasound2-dev \
    libdav1d-dev \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
    libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
