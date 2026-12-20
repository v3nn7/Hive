export const archive = "Hive-branding.zip";

// The page and the static build use the same list. Paths are relative to port/.
export const collections = [
  {
    title: "App Icon and Wallpaper",
    items: [
      {
        name: "App Icon",
        files: [
          ["AppIcon.png", "1024 × 1024"],
          ["assets/icon.png", "256 × 256"],
          ["AppIcon.ico", "Windows"],
        ],
      },
      { name: "4K Wallpaper", files: [["assets/hive-wallpaper.png", "3840 × 2160"]] },
    ],
  },
  {
    title: "Installers",
    items: [
      { name: "Windows Sidebar", files: [["assets/wizard.bmp", "492 × 906"]] },
      { name: "Windows Header", files: [["assets/wizard-small.bmp", "165 × 159"]] },
    ],
  },
] as const;

export function downloadUrl(path: string) {
  return `/downloads/${path.split("/").pop()}`;
}
