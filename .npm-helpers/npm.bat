@echo off
rem npm.bat wrapper: forward to npm.cmd (new npm ships only .cmd;
rem Gradle rust plugin looks for npm.bat)
"C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js" %*
