const day = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric",
  month: "long",
  year: "numeric",
});

export function dayLabel(timestamp: number): string {
  return day.format(timestamp * 1000);
}
