<script lang="ts" module>
  const paths = {
    grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
    heart: 'M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z',
    map: 'M9 4L3 6v14l6-2 6 2 6-2V4l-6 2zM9 4v14M15 6v14',
    chat: 'M5 5h14a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-8l-4 4v-4H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z',
    copy: 'M9 9h10v10H9zM5 15V5h10',
    phone: 'M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM11 18h2',
    trash: 'M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12M10 11v5M14 11v5',
    sliders: 'M4 7h10M18 7h2M4 17h2M10 17h10M14 5v4M6 15v4',
    person: 'M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2M9 10h.01M15 10h.01M9.5 14.5c.7.7 1.5 1 2.5 1s1.8-.3 2.5-1',
    calendar: 'M5 6h14v14H5zM5 10h14M9 4v4M15 4v4M9.5 15l2 2 3.5-3.5',
    refresh: 'M20 11a8 8 0 0 0-14-4L4 9M4 4v5h5M4 13a8 8 0 0 0 14 4l2-2M20 20v-5h-5',
    search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
    pencil: 'M4 20l4-1 11-11-3-3L5 16zM14 7l3 3',
    merge: 'M8 7h8M8 17h8M12 7v10',
    photo: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4',
    eyeoff: 'M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6zM4 4l16 16',
    lock: 'M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3',
    x: 'M6 6l12 12M18 6L6 18',
    arrow: 'M5 12h14M13 6l6 6-6 6',
    chevl: 'M15 5l-7 7 7 7',
    chevr: 'M9 5l7 7-7 7',
    warn: 'M12 8v5M12 16.5v.5M10.3 4.2L2.8 17.4A2 2 0 0 0 4.5 20.4h15a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0z',
    personx: 'M12 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM5 20c0-3.5 3.2-6 7-6s7 2.5 7 6M18 4l4 4M22 4l-4 4',
    star: 'M12 3l2.6 5.6 6 .7-4.5 4.1 1.2 6L12 16.5 6.7 19.4l1.2-6L3.4 9.3l6-.7z',
    info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v6M12 7.5v.5',
    pin: 'M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11zM12 7.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z',
    sweep: 'M14 4l6 6M12.5 5.5l6 6-8 8-6-6zM8 13l3 3M4 20l3-3',
    filter: 'M4 5h16l-6 8v6l-4-2v-4z',
    select: 'M8.5 12.5l2.5 2.5 4.5-5M3.5 12a8.5 8.5 0 1 0 17 0 8.5 8.5 0 1 0-17 0',
    more: 'M5 12h.01M12 12h.01M19 12h.01',
    play: 'M8 5l11 7-11 7z',
    check: 'M5 12.5l4.5 4.5L19 7.5',
    brand: 'M3.5 12a8.5 8.5 0 1 0 17 0 8.5 8.5 0 1 0-17 0M12 3.5l4 7M20 9l-8 1M18 18l-4-7M6 18l4-7M4 9l8 1',
    sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M5.6 18.4L7 17M17 7l1.4-1.4',
    moon: 'M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z'
  } as const;
  export type IconName = keyof typeof paths;
</script>

<script lang="ts">
  let { name, size = '', filled = false }: { name: IconName; size?: '' | 'l' | 'xl'; filled?: boolean } = $props();
</script>

<svg class="i {size}" class:f={filled} viewBox="0 0 24 24" aria-hidden="true"><path d={paths[name]} /></svg>
