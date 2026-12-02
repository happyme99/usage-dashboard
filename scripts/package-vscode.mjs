import {mkdtemp, mkdir, copyFile, writeFile, rm} from "node:fs/promises";
import {spawnSync} from "node:child_process";
import {tmpdir} from "node:os";
import {dirname, join, resolve} from "node:path";
import {fileURLToPath} from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const temporary = await mkdtemp(join(tmpdir(), "usage-vsix-"));
try {
  await mkdir(join(temporary, "extension"));
  for (const name of ["package.json", "extension.js"]) {
    await copyFile(join(root, "vscode", name), join(temporary, "extension", name));
  }
  await writeFile(join(temporary, "[Content_Types].xml"), '<?xml version="1.0" encoding="utf-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="json" ContentType="application/json"/><Default Extension="js" ContentType="application/javascript"/><Default Extension="vsixmanifest" ContentType="text/xml"/></Types>');
  await writeFile(join(temporary, "extension.vsixmanifest"), '<?xml version="1.0" encoding="utf-8"?><PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011"><Metadata><Identity Language="en-US" Id="usage-dashboard" Version="0.2.3" Publisher="happyme99"/><DisplayName>Usage Dashboard</DisplayName><Description xml:space="preserve">Claude, Codex, and GPU usage beside your terminal.</Description><Tags>usage,gpu</Tags><Categories>Other</Categories><GalleryFlags>Public</GalleryFlags><Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="^1.106.0"/><Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="workspace"/></Properties></Metadata><Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation><Dependencies/><Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets></PackageManifest>');
  const artifact = join(root, "vscode", "usage-dashboard.vsix");
  await rm(artifact, {force: true});
  const result = spawnSync("zip", ["-q", "-r", artifact, "."], {cwd: temporary, stdio: "inherit"});
  if (result.status !== 0) throw new Error("VSIX packaging failed. Install zip and retry.");
  console.log(artifact);
} finally {
  await rm(temporary, {recursive: true, force: true});
}
