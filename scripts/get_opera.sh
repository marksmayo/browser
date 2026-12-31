#!/usr/bin/env bash
# Install Opera on a CI machine and, on macOS, the driver that WebDriver needs to control it.
# Nothing here is fatal: a browser that cannot be had is left out of the results.
case "$RUNNER_OS" in
  macOS)
    brew install --quiet --cask opera
    mkdir -p "$RUNNER_TEMP/operadriver"
    gh release download -R operasoftware/operachromiumdriver -p 'operadriver_mac_arm64.zip' -D "$RUNNER_TEMP/operadriver"
    unzip -qo "$RUNNER_TEMP/operadriver/operadriver_mac_arm64.zip" -d "$RUNNER_TEMP/operadriver"
    driver=$(find "$RUNNER_TEMP/operadriver" -type f -name operadriver | head -1)
    [ -n "$driver" ] && chmod +x "$driver" && echo "OPERADRIVER=$driver" >> "$GITHUB_ENV"
    ;;
  Linux)
    driver_zip=operadriver_linux64.zip
    wget -qO- https://deb.opera.com/archive.key | sudo gpg --dearmor -o /usr/share/keyrings/opera.gpg
    echo "deb [signed-by=/usr/share/keyrings/opera.gpg] https://deb.opera.com/opera-stable/ stable non-free" | sudo tee /etc/apt/sources.list.d/opera.list
    sudo apt-get update -q >/dev/null
    # Without the desktop's settings schemas Opera ends as soon as it starts.
    sudo DEBIAN_FRONTEND=noninteractive apt-get install -yq opera-stable gsettings-desktop-schemas >/dev/null
    ;;
  Windows)
    driver_zip=operadriver_win64.zip
    choco install opera -y --no-progress | tail -1
    ;;
esac
# The driver that steers Opera for the benchmark, where it was not fetched above. The latest one is
# for the latest Opera; if it does not fit the Opera that was installed, Opera is left untimed.
if [ -n "$driver_zip" ] && [ -n "$RUNNER_TEMP" ]; then
  mkdir -p "$RUNNER_TEMP/operadriver"
  gh release download -R operasoftware/operachromiumdriver -p "$driver_zip" -D "$RUNNER_TEMP/operadriver" --clobber
  # The shell on Windows has no unzip.
  unzip -qo "$RUNNER_TEMP/operadriver/$driver_zip" -d "$RUNNER_TEMP/operadriver" 2>/dev/null ||
    python -m zipfile -e "$RUNNER_TEMP/operadriver/$driver_zip" "$RUNNER_TEMP/operadriver"
  driver=$(find "$RUNNER_TEMP/operadriver" -type f \( -name operadriver -o -name operadriver.exe \) | head -1)
  if [ -n "$driver" ]; then
    chmod +x "$driver"
    [ "$RUNNER_OS" = Windows ] && driver=$(cygpath -w "$driver")
    echo "OPERADRIVER=$driver" >> "$GITHUB_ENV"
  fi
fi
exit 0
