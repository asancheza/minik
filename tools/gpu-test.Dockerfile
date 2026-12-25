# Private validation only; never replaces the user's cached development image.
FROM minik-storage-dev
RUN apt-get update -qq && \
    apt-get install -y --no-install-recommends qemu-system-gui libgl1-mesa-dri xvfb mesa-utils && \
    rm -rf /var/lib/apt/lists
