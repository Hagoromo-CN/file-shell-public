@echo off
rem npx.bat wrapper: forward to npx-cli.js (Gradle plugins look for npx.bat)
"C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npx-cli.js" %*
