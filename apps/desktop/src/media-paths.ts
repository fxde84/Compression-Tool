// File dialogs and Explorer drops can spell the same Windows path differently.
export function mediaPathKey(path: string) {
  return path.replace(/\//g, "\\").replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "").toLowerCase();
}

export function additionalMediaPaths(current: string[], picked: string[]) {
  const keys = new Set(current.map(mediaPathKey));
  return picked.filter(path => {
    const key = mediaPathKey(path);
    if (keys.has(key)) return false;
    keys.add(key);
    return true;
  });
}

export function mediaFolder(path: string) {
  return path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
}
