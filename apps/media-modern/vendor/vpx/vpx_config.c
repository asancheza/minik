/* Copyright (c) 2011 The WebM project authors. All Rights Reserved. */
/*  */
/* Use of this source code is governed by a BSD-style license */
/* that can be found in the LICENSE file in the root of the source */
/* tree. An additional intellectual property rights grant can be found */
/* in the file PATENTS.  All contributing project authors may */
/* be found in the AUTHORS file in the root of the source tree. */
#include "vpx/vpx_codec.h"
static const char* const cfg = "--target=generic-gnu --disable-vp8 --disable-vp9-encoder --disable-vp9-highbitdepth --disable-multithread --disable-runtime-cpu-detect --disable-examples --disable-tools --disable-docs --disable-unit-tests --disable-webm-io --disable-libyuv --size-limit=320x240 --extra-cflags=-fno-pie -ffreestanding -fno-stack-protector -mno-red-zone -fstack-usage -ffunction-sections -fdata-sections";
const char *vpx_codec_build_config(void) {return cfg;}
