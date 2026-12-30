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
    wget -qO- https://deb.opera.com/archive.key | sudo gpg --dearmor -o /usr/share/keyrings/opera.gpg
    echo "deb [signed-by=/usr/share/keyrings/opera.gpg] https://deb.opera.com/opera-stable/ stable non-free" | sudo tee /etc/apt/sources.list.d/opera.list
    sudo apt-get update -q >/dev/null
    sudo DEBIAN_FRONTEND=noninteractive apt-get install -yq opera-stable >/dev/null
    ;;
  Windows) choco install opera -y --no-progress | tail -1 ;;
esac
exit 0
