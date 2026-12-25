#!/bin/bash
set -eu
cd "$(dirname "$0")"
echo "Opening the Sales example. Keep this window open. Press Control+C to stop."
exec ./kalq-studio --project ../example-projects/sales
