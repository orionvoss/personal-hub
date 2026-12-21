// The mail account and local annotation forms share only these bounded text conversions.
export function tags(value) {
  return [
    ...new Set(
      value
        .split(",")
        .map((v) => v.trim())
        .filter(Boolean),
    ),
  ];
}
export function links(value) {
  return value
    .split("\n")
    .map((v) => v.trim())
    .filter(Boolean)
    .map((v) => {
      const [kind, id, ...rest] = v.split(":");
      if (rest.length) throw new Error("关联格式为类型:ID，每行一项。");
      return { kind, id };
    });
}
