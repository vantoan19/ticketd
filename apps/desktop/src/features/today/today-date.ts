export function nextDate(day: string, by = 1) {
  const date = new Date(`${day}T12:00:00Z`);
  date.setUTCDate(date.getUTCDate() + by);
  return date.toISOString().slice(0, 10);
}

export function moveReminder(dueAt: string, day: string) {
  const previous = new Date(dueAt);
  const calendarDate = previous.getHours() < 4 ? nextDate(day) : day;
  return new Date(
    `${calendarDate}T${[
      previous.getHours(),
      previous.getMinutes(),
      previous.getSeconds(),
    ]
      .map((part) => String(part).padStart(2, "0"))
      .join(":")}`,
  )
    .toISOString()
    .replace(".000Z", "Z");
}

export function formatDate(day: string, options: Intl.DateTimeFormatOptions) {
  return new Intl.DateTimeFormat(undefined, {
    ...options,
    timeZone: "UTC",
  }).format(new Date(`${day}T12:00:00Z`));
}
