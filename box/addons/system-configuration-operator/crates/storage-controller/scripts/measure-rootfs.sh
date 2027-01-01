#!/bin/sh
set -eu
df --output=pcent / | tail -n1 | tr -dc '0-9'
echo
