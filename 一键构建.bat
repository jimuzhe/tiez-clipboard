@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"
title TieZ 增强版 - 一键构建便携版

echo ============================================
echo  TieZ 增强版 一键构建（便携版 exe）
echo  需要：Node.js 20+、Rust stable、VS2022 C++ 工具链
echo ============================================
echo.

where node >nul 2>nul
if errorlevel 1 (
  echo [错误] 没找到 Node.js，请先安装 Node.js 20 或更高版本。
  pause
  exit /b 1
)
where cargo >nul 2>nul
if errorlevel 1 (
  echo [错误] 没找到 cargo，请先安装 Rust：https://rustup.rs
  pause
  exit /b 1
)

echo [1/4] 安装前端依赖 npm ci ...
call npm ci
if errorlevel 1 goto :fail

echo.
echo [2/4] 应用版本号 ...
call node scripts\apply-app-version.mjs windows
if errorlevel 1 goto :fail

echo.
echo [3/4] 构建便携版（首次较慢，请耐心等）...
call npx tauri build --no-bundle --features portable
if errorlevel 1 goto :fail

echo.
echo [4/4] 复制 exe 到当前文件夹 ...
if not exist "src-tauri\target\release\tiez-app.exe" goto :fail
copy /y "src-tauri\target\release\tiez-app.exe" "tiez-app.exe" >nul
if not exist "data" mkdir "data"

echo.
echo 构建成功！双击 tiez-app.exe 即可运行，data 文件夹保存你的数据。
start "" explorer.exe "%~dp0"
pause
exit /b 0

:fail
echo.
echo [失败] 构建未完成，请看上面的错误信息。
pause
exit /b 1
