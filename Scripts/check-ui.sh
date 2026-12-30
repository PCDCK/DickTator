#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .build/ui
swiftc -parse-as-library -O -whole-module-optimization -I Sources/CTinyASR -module-name Core -emit-module -emit-object Sources/Core/*.swift \
  -o .build/ui/Core.o -emit-module-path .build/ui/Core.swiftmodule
swiftc -O -parse-as-library -I Sources/CTinyASR -I .build/ui .build/ui/Core.o Vendor/lib/libdicktator_core.a Scripts/CheckHotkeys.swift \
  Sources/DickTator/{Settings,Hotkeys}/*.swift -o .build/ui/CheckHotkeys
.build/ui/CheckHotkeys
artwork="Design/Icons/Hint-Series/52-Pulse-Straight"
cp "$artwork"/{DickTator.icns,MenuTemplate.png,MenuTemplate@2x.png} .build/ui/
swiftc -O -parse-as-library -I Sources/CTinyASR -I .build/ui .build/ui/Core.o Vendor/lib/libdicktator_core.a \
  Scripts/CheckOverlay.swift Sources/DickTator/UI/*.swift Sources/DickTator/Updates/*.swift Sources/DickTator/Settings/*.swift \
  Sources/DickTator/Audio/Microphones.swift -o .build/ui/CheckOverlay
.build/ui/CheckOverlay "$@"
