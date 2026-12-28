// The latest release and the links the page shows. The Pages workflow writes `version` from the
// latest release on every deploy. While it is empty there is nothing to download yet, and the
// download cards lead to the build steps instead.
window.FACTS = {
  version: "",
  repo: "https://github.com/nanaagyei/mugenboard",
  files: {
    mac: "Mugen.dmg",
    windows: "Mugen-windows-x64.zip",
    windowsArm: "Mugen-windows-arm64.zip",
    linux: "Mugen-linux-x86_64.tar.gz",
  },
  build: { mac: "mac", windows: "windows", linux: "linux" },
};
