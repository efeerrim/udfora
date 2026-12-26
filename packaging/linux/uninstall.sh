#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
exec "$(dirname "$0")/install.sh" uninstall
