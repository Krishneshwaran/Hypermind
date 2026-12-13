import { Maximize2, Minus, Plus } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { LineSegmentsGeometry } from 'three/examples/jsm/lines/LineSegmentsGeometry.js'
import { CSS2DObject, CSS2DRenderer } from 'three/examples/jsm/renderers/CSS2DRenderer.js'
import { cn } from '@/lib/utils'

export type ScenePoint = { id: string; x: number; y: number; z: number | null; cluster_id: string | null; title: string | null }
export type SceneCluster = { id: string; label: string; center: [number, number]; center_z: number | null; color: string; size: number }

const BG = '#ffffff'
const RADIUS = 0.034
type Edge = { i: number; j: number; bridge: boolean }
const HOME = new THREE.Vector3(0, 0.35, 3.1)

type Props<P extends ScenePoint> = {
  points: P[]
  clusters: SceneCluster[]
  active: Set<string>
  filtered: boolean
  /** Group hovered in the side panel: its items stay bright, the rest fade. */
  emphasis?: string | null
  showGroupLabels?: boolean
  className?: string
  selected: string | null
  colorOf: (p: P) => string
  onHover: (h: { p: P; x: number; y: number } | null) => void
  onSelect: (id: string | null) => void
  onOpen: (id: string) => void
}

type Scene = {
  renderer: THREE.WebGLRenderer
  labels: CSS2DRenderer
  camera: THREE.PerspectiveCamera
  controls: OrbitControls
  scene: THREE.Scene
  dots: THREE.InstancedMesh | null
  halos: THREE.Points | null
  links: LineSegments2 | null // inside groups, group colour
  bridges: LineSegments2 | null // nearest link between two groups, dashed grey
  focus: LineSegments2 | null // the selected item's connections, dark
  edges: Edge[]
  groupLabels: CSS2DObject[]
  titleLabels: CSS2DObject[]
  itemLabel: CSS2DObject
  glide: ((target: THREE.Vector3, distance: number) => void) | null
  radius: number
  center: THREE.Vector3
  moved: boolean // the user rotated or zoomed: stop refitting on resize
}

const pos = (p: { x: number; y: number; z: number | null }) => new THREE.Vector3(p.x, -p.y, p.z ?? 0)

/** Camera distance at which a sphere of `radius` fits the narrower side of the view (phones are portrait). */
function fitDistance(camera: THREE.PerspectiveCamera, radius: number) {
  const v = THREE.MathUtils.degToRad(camera.fov) / 2
  const h = Math.atan(Math.tan(v) * camera.aspect)
  return (radius * 1.1) / Math.sin(Math.min(v, h)) // a little room for group names at the edge
}

/** Soft round sprite for the glow around each item. */
function haloTexture() {
  const c = document.createElement('canvas')
  c.width = c.height = 64
  const g = c.getContext('2d')!
  const grad = g.createRadialGradient(32, 32, 0, 32, 32, 32)
  grad.addColorStop(0, 'rgba(255,255,255,0.9)')
  grad.addColorStop(0.35, 'rgba(255,255,255,0.25)')
  grad.addColorStop(1, 'rgba(255,255,255,0)')
  g.fillStyle = grad
  g.fillRect(0, 0, 64, 64)
  return new THREE.CanvasTexture(c)
}

/** 3D team map (three.js): items as lit spheres with a glow, faint lines to each item's nearest
 * neighbours in the layout, group names floating at the group centres. */
export function MapScene<P extends ScenePoint>({
  points, clusters, active, filtered, emphasis = null, showGroupLabels = true, className, selected, colorOf, onHover, onSelect, onOpen,
}: Props<P>) {
  const host = useRef<HTMLDivElement>(null)
  const s = useRef<Scene | null>(null)
  const [failed, setFailed] = useState(false)
  // Latest props for the event handlers set up once below.
  const live = useRef({ points, onHover, onSelect, onOpen })
  live.current = { points, onHover, onSelect, onOpen }

  // 1. Renderer, camera, controls, loop. Created once.
  useEffect(() => {
    const el = host.current
    if (!el) return
    let renderer: THREE.WebGLRenderer
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true })
    } catch {
      setFailed(true) // no WebGL (old browser, disabled GPU)
      return
    }
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    renderer.setClearColor(BG)
    el.appendChild(renderer.domElement)
    const labels = new CSS2DRenderer()
    labels.domElement.style.position = 'absolute'
    labels.domElement.style.inset = '0'
    labels.domElement.style.pointerEvents = 'none'
    el.appendChild(labels.domElement)

    const scene = new THREE.Scene()
    scene.fog = new THREE.FogExp2(BG, 0.16) // far items fade a little: depth cue
    scene.add(new THREE.AmbientLight('#ffffff', 1.4))
    const sun = new THREE.DirectionalLight('#ffffff', 1.6)
    sun.position.set(2, 3, 4)
    scene.add(sun)
    const camera = new THREE.PerspectiveCamera(50, 1, 0.01, 50)
    camera.position.copy(HOME)
    const controls = new OrbitControls(camera, renderer.domElement)
    controls.enableDamping = true
    controls.dampingFactor = 0.08
    controls.minDistance = 0.3
    controls.maxDistance = 8
    controls.autoRotate = false // moving labels are hard to read; the user rotates when they want depth
    controls.autoRotateSpeed = 0.4
    controls.addEventListener('start', () => {
      controls.autoRotate = false // the user takes over
      if (s.current) s.current.moved = true
    })

    const tag = document.createElement('div')
    tag.className = 'pointer-events-none max-w-56 truncate rounded-md bg-stone-900 px-2 py-0.5 text-[11px] font-medium text-white shadow'
    const itemLabel = new CSS2DObject(tag)
    itemLabel.visible = false
    scene.add(itemLabel)

    let flight: { from: THREE.Vector3; to: THREE.Vector3; fromT: THREE.Vector3; toT: THREE.Vector3; t0: number } | null = null
    const glide = (target: THREE.Vector3, distance: number) => {
      const dir = camera.position.clone().sub(controls.target).normalize()
      flight = { from: camera.position.clone(), to: target.clone().add(dir.multiplyScalar(distance)), fromT: controls.target.clone(), toT: target.clone(), t0: performance.now() }
    }
    s.current = { renderer, labels, camera, controls, scene, dots: null, halos: null, links: null, bridges: null, focus: null, edges: [], groupLabels: [], titleLabels: [], itemLabel, glide, radius: 1.3, center: new THREE.Vector3(), moved: false }

    const resize = () => {
      const w = el.clientWidth, h = el.clientHeight
      renderer.setSize(w, h)
      labels.setSize(w, h)
      for (const l of [s.current?.links, s.current?.bridges, s.current?.focus]) l?.material.resolution.set(w, h) // fat lines need the canvas size
      if (!w || !h) return // not laid out yet; the observer calls again
      camera.aspect = w / h
      camera.updateProjectionMatrix()
      const sc = s.current
      if (sc && !sc.moved) {
        controls.target.copy(sc.center)
        camera.position.copy(sc.center).add(HOME.clone().setLength(fitDistance(camera, sc.radius)))
      }
    }
    const ro = new ResizeObserver(resize)
    ro.observe(el)
    resize()

    // Group names that overlap: keep the bigger group's name (clusters arrive largest first).
    let lastDeclutter = 0
    const declutter = () => {
      const kept: DOMRect[] = []
      for (const l of s.current?.groupLabels ?? []) {
        const el = l.element
        el.style.visibility = 'visible'
        const r = el.getBoundingClientRect()
        const hit = kept.some(k => r.left < k.right && r.right > k.left && r.top < k.bottom && r.bottom > k.top)
        if (hit) el.style.visibility = 'hidden'
        else kept.push(r)
      }
    }
    let frame = 0
    const loop = (now: number) => {
      if (flight) {
        const t = Math.min(1, (now - flight.t0) / 650), e = 1 - (1 - t) ** 3 // ease-out cubic
        camera.position.lerpVectors(flight.from, flight.to, e)
        controls.target.lerpVectors(flight.fromT, flight.toT, e)
        if (t === 1) flight = null
      }
      controls.update()
      renderer.render(scene, camera)
      labels.render(scene, camera)
      if (now - lastDeclutter > 200) {
        lastDeclutter = now
        declutter()
      }
      frame = requestAnimationFrame(loop)
    }
    frame = requestAnimationFrame(loop)

    // Pointer: hover (raycast the instanced spheres), click selects, double-click opens.
    const ray = new THREE.Raycaster()
    const ndc = new THREE.Vector2()
    let down: { x: number; y: number } | null = null
    const pick = (e: PointerEvent | MouseEvent) => {
      const sc = s.current
      if (!sc?.dots) return null
      const r = renderer.domElement.getBoundingClientRect()
      ndc.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1)
      ray.setFromCamera(ndc, camera)
      const hit = ray.intersectObject(sc.dots)[0]
      return hit?.instanceId !== undefined ? live.current.points[hit.instanceId] ?? null : null
    }
    const onMove = (e: PointerEvent) => {
      if (down) return
      const p = pick(e)
      const r = renderer.domElement.getBoundingClientRect()
      renderer.domElement.style.cursor = p ? 'pointer' : 'grab'
      live.current.onHover(p ? { p, x: e.clientX - r.left, y: e.clientY - r.top } : null)
    }
    const onDown = (e: PointerEvent) => (down = { x: e.clientX, y: e.clientY })
    const onUp = (e: PointerEvent) => {
      const d = down
      down = null
      if (d && Math.abs(e.clientX - d.x) + Math.abs(e.clientY - d.y) < 4) live.current.onSelect(pick(e)?.id ?? null)
    }
    const onDbl = (e: MouseEvent) => { const p = pick(e); if (p) live.current.onOpen(p.id) }
    const onLeave = () => live.current.onHover(null)
    const cv = renderer.domElement
    cv.addEventListener('pointermove', onMove)
    cv.addEventListener('pointerdown', onDown)
    cv.addEventListener('pointerup', onUp)
    cv.addEventListener('dblclick', onDbl)
    cv.addEventListener('pointerleave', onLeave)

    return () => {
      cancelAnimationFrame(frame)
      ro.disconnect()
      cv.removeEventListener('pointermove', onMove)
      cv.removeEventListener('pointerdown', onDown)
      cv.removeEventListener('pointerup', onUp)
      cv.removeEventListener('dblclick', onDbl)
      cv.removeEventListener('pointerleave', onLeave)
      controls.dispose()
      scene.traverse(o => {
        const m = o as THREE.Mesh
        m.geometry?.dispose()
        const mat = m.material as THREE.Material | THREE.Material[] | undefined
        ;(Array.isArray(mat) ? mat : mat ? [mat] : []).forEach(x => x.dispose())
      })
      renderer.dispose()
      el.replaceChildren()
      s.current = null
    }
  }, [])

  // 2. Geometry for the current points: spheres, glows, neighbour lines, group labels.
  useEffect(() => {
    const sc = s.current
    if (!sc) return
    for (const o of [sc.dots, sc.halos, sc.links, sc.bridges, sc.focus]) {
      if (!o) continue
      sc.scene.remove(o)
      o.geometry.dispose()
      ;(o.material as THREE.Material).dispose()
    }
    sc.groupLabels.forEach(l => { sc.scene.remove(l); l.element.remove() })

    const vs = points.map(pos)
    const dots = new THREE.InstancedMesh(new THREE.SphereGeometry(RADIUS, 20, 14), new THREE.MeshStandardMaterial({ roughness: 0.45, metalness: 0.05 }), points.length)
    const m = new THREE.Matrix4()
    vs.forEach((v, i) => dots.setMatrixAt(i, m.makeTranslation(v.x, v.y, v.z)))
    dots.instanceColor = new THREE.InstancedBufferAttribute(new Float32Array(points.length * 3), 3)

    const hg = new THREE.BufferGeometry()
    hg.setAttribute('position', new THREE.Float32BufferAttribute(vs.flatMap(v => [v.x, v.y, v.z]), 3))
    hg.setAttribute('color', new THREE.Float32BufferAttribute(new Float32Array(points.length * 3), 3))
    const halos = new THREE.Points(hg, new THREE.PointsMaterial({
      size: 0.3, map: haloTexture(), vertexColors: true, transparent: true, opacity: 0.28,
      depthWrite: false, blending: THREE.NormalBlending, sizeAttenuation: true,
    }))

    // Connections. Inside a group: its minimum spanning tree (every item joined to its closest
    // group-mate, no loops), drawn in the group colour. Between groups: one dashed grey bridge from
    // each group to its nearest other group. Fat lines (LineSegments2): WebGL's own lines are 1 px.
    const edges: Edge[] = []
    const byGroup = new Map<string, number[]>()
    points.forEach((p, i) => { if (p.cluster_id) byGroup.set(p.cluster_id, [...(byGroup.get(p.cluster_id) ?? []), i]) })
    for (const idx of byGroup.values()) {
      const inTree = new Set([idx[0]])
      const best = new Map(idx.slice(1).map(i => [i, { d: vs[i].distanceToSquared(vs[idx[0]]), from: idx[0] }]))
      while (best.size) {
        let next = -1, nd = Infinity
        for (const [i, b] of best) if (b.d < nd) { nd = b.d; next = i }
        edges.push({ i: best.get(next)!.from, j: next, bridge: false })
        best.delete(next)
        inTree.add(next)
        for (const [i, b] of best) {
          const d = vs[i].distanceToSquared(vs[next])
          if (d < b.d) best.set(i, { d, from: next })
        }
      }
    }
    const bridgeSeen = new Set<string>()
    const groupOf = (i: number) => points[i].cluster_id ?? `solo:${i}`
    const groups = [...byGroup.keys(), ...points.flatMap((p, i) => (p.cluster_id ? [] : [`solo:${i}`]))]
    for (const g of groups) {
      let bi = -1, bj = -1, bd = Infinity
      vs.forEach((a, i) => {
        if (groupOf(i) !== g) return
        vs.forEach((b, j) => {
          if (groupOf(j) === g) return
          const d = a.distanceToSquared(b)
          if (d < bd) { bd = d; bi = i; bj = j }
        })
      })
      if (bi < 0) continue
      const key = [groupOf(bi), groupOf(bj)].sort().join('|')
      if (bridgeSeen.has(key)) continue
      bridgeSeen.add(key)
      edges.push({ i: bi, j: bj, bridge: true })
    }
    const makeLines = (list: Edge[], mat: LineMaterial) => {
      const g = new LineSegmentsGeometry()
      g.setPositions(list.flatMap(e => [vs[e.i].x, vs[e.i].y, vs[e.i].z, vs[e.j].x, vs[e.j].y, vs[e.j].z]))
      g.setColors(new Array(list.length * 6).fill(0.6))
      const l = new LineSegments2(g, mat)
      l.computeLineDistances()
      return l
    }
    const res = new THREE.Vector2()
    sc.renderer.getSize(res)
    const links = makeLines(edges.filter(e => !e.bridge), new LineMaterial({ vertexColors: true, linewidth: 2.2, transparent: true, opacity: 0.85, depthWrite: false, resolution: res }))
    const bridges = makeLines(edges.filter(e => e.bridge), new LineMaterial({
      color: '#94a3b8', linewidth: 1.4, transparent: true, opacity: 0.9, dashed: true, dashSize: 0.035, gapSize: 0.025, depthWrite: false, resolution: res,
    }))

    // Group names as pills (Nomic / Embedding Atlas style): coloured dot, name, count. Bigger groups
    // get bolder text, and declutter keeps the bigger group's name when two collide.
    const maxSize = Math.max(1, ...clusters.map(c => c.size))
    const groupLabels = [...clusters].sort((a, b) => b.size - a.size).map(c => {
      const div = document.createElement('div')
      div.className = 'pointer-events-none flex items-center gap-1.5 whitespace-nowrap rounded-full border border-black/5 bg-white/90 px-2 py-0.5 font-semibold tracking-tight text-stone-800 shadow-sm backdrop-blur-sm transition-opacity duration-200'
      div.style.fontSize = `${11 + Math.round((c.size / maxSize) * 2)}px`
      const dot = document.createElement('span')
      dot.style.cssText = `width:7px;height:7px;border-radius:9999px;background:${c.color};flex-shrink:0`
      const name = document.createElement('span')
      name.textContent = c.label
      const count = document.createElement('span')
      count.className = 'font-normal text-stone-400 tabular-nums'
      count.textContent = String(c.size)
      div.append(dot, name, count)
      div.dataset.cluster = c.id
      const l = new CSS2DObject(div)
      l.position.copy(pos({ x: c.center[0], y: c.center[1], z: c.center_z })).add(new THREE.Vector3(0, 0.07, 0))
      sc.scene.add(l)
      return l
    })
    sc.scene.add(bridges, links, halos, dots)
    // Fit every item (bounding sphere), with a small margin for the group names.
    const sphere = new THREE.Sphere().setFromPoints(vs.length ? vs : [new THREE.Vector3()])
    Object.assign(sc, { dots, halos, links, bridges, focus: null, edges, groupLabels, radius: Math.max(0.25, sphere.radius), center: sphere.center.clone() })
    if (!sc.moved) {
      sc.controls.target.copy(sc.center)
      sc.camera.position.copy(sc.center).add(HOME.clone().setLength(fitDistance(sc.camera, sc.radius)))
    }
  }, [points, clusters])

  // 3. Colours, dimming and the selection; cheap, runs on every filter change.
  useEffect(() => {
    const sc = s.current
    if (!sc?.dots || !sc.halos) return
    const bg = new THREE.Color(BG), c = new THREE.Color(), m = new THREE.Matrix4()
    const hc = sc.halos.geometry.getAttribute('color') as THREE.BufferAttribute
    points.forEach((p, i) => {
      const on = (!filtered || active.has(p.id)) && (!emphasis || p.cluster_id === emphasis)
      c.set(colorOf(p))
      if (!on) c.lerp(bg, 0.82)
      sc.dots!.setColorAt(i, c)
      hc.setXYZ(i, on ? c.r : bg.r, on ? c.g : bg.g, on ? c.b : bg.b) // background colour = no visible glow
      const v = pos(p), k = p.id === selected ? 1.9 : on ? 1 : 0.7
      sc.dots!.setMatrixAt(i, m.compose(v, new THREE.Quaternion(), new THREE.Vector3(k, k, k)))
    })
    sc.dots.instanceColor!.needsUpdate = true
    sc.dots.instanceMatrix.needsUpdate = true
    hc.needsUpdate = true
    // Lines: group colour inside a group, faded when either end is filtered out.
    if (sc.links && sc.bridges) {
      const inner = sc.edges.filter(e => !e.bridge)
      const col: number[] = []
      const lc = new THREE.Color()
      for (const e of inner) {
        const a = points[e.i], b = points[e.j]
        const on = (!filtered || (active.has(a.id) && active.has(b.id))) && (!emphasis || a.cluster_id === emphasis)
        lc.set(colorOf(a)).lerp(bg, on ? 0.15 : 0.88)
        col.push(lc.r, lc.g, lc.b, lc.r, lc.g, lc.b)
      }
      if (col.length) sc.links.geometry.setColors(col)
      sc.bridges.material.opacity = filtered || emphasis ? 0.25 : 0.9
    }
    // The selected item's own connections, drawn dark and thick on top.
    if (sc.focus) { sc.scene.remove(sc.focus); sc.focus.geometry.dispose(); sc.focus.material.dispose(); sc.focus = null }
    const si = points.findIndex(p => p.id === selected)
    const mine = si < 0 ? [] : sc.edges.filter(e => e.i === si || e.j === si)
    if (mine.length) {
      const g = new LineSegmentsGeometry()
      g.setPositions(mine.flatMap(e => { const a = pos(points[e.i]), b = pos(points[e.j]); return [a.x, a.y, a.z, b.x, b.y, b.z] }))
      const res = new THREE.Vector2()
      sc.renderer.getSize(res)
      sc.focus = new LineSegments2(g, new LineMaterial({ color: '#1c1c1c', linewidth: 3.2, transparent: true, opacity: 0.9, depthWrite: false, resolution: res }))
      sc.scene.add(sc.focus)
    }
    sc.groupLabels.forEach(l => {
      const mine = l.element.dataset.cluster
      l.element.style.display = showGroupLabels ? '' : 'none'
      l.element.style.opacity = emphasis ? (mine === emphasis ? '1' : '0.25') : filtered ? '0.4' : '1'
    })
    // Name the matches when a search or filter leaves only a few.
    sc.titleLabels.forEach(l => { sc.scene.remove(l); l.element.remove() })
    const matches = filtered ? points.filter(p => active.has(p.id) && p.id !== selected) : []
    sc.titleLabels = matches.length <= 15 ? matches.map(p => {
      const div = document.createElement('div')
      div.className = 'pointer-events-none max-w-48 truncate rounded-md bg-white/90 px-1.5 py-0.5 text-[11px] text-stone-700 shadow-sm'
      div.textContent = p.title ?? '(untitled)'
      const l = new CSS2DObject(div)
      l.position.copy(pos(p)).add(new THREE.Vector3(0, -0.075, 0))
      sc.scene.add(l)
      return l
    }) : []
    const sel = points.find(p => p.id === selected)
    sc.itemLabel.visible = !!sel
    if (sel) {
      sc.itemLabel.element.textContent = sel.title ?? '(untitled)'
      sc.itemLabel.position.copy(pos(sel)).add(new THREE.Vector3(0, 0.08, 0))
    }
  }, [points, clusters, active, filtered, emphasis, showGroupLabels, selected, colorOf]) // clusters: recolour after a geometry rebuild

  // 4. Frame the matching items when a search or filter narrows the map; show all when cleared.
  const activeKey = filtered ? [...active].sort().join(',') : ''
  useEffect(() => {
    const sc = s.current
    if (!sc?.glide) return
    const on = points.filter(p => !filtered || active.has(p.id))
    if (!on.length) return
    const sphere = new THREE.Sphere().setFromPoints(on.map(pos))
    if (filtered) sc.controls.autoRotate = false
    sc.glide(filtered ? sphere.center : sc.center, filtered ? Math.max(1.5, fitDistance(sc.camera, sphere.radius)) : fitDistance(sc.camera, sc.radius))
  }, [activeKey]) // reframe only when the set of matches changes

  const zoom = (f: number) => {
    const sc = s.current
    if (!sc?.glide) return
    sc.glide(sc.controls.target.clone(), Math.min(8, Math.max(0.3, sc.camera.position.distanceTo(sc.controls.target) * f)))
  }
  const reset = () => {
    const sc = s.current
    if (!sc?.glide) return
    sc.moved = false
    sc.glide(sc.center, fitDistance(sc.camera, sc.radius))
  }

  if (failed) {
    return <div className={cn('grid place-items-center bg-card text-sm text-muted-foreground', className)}>This browser cannot show 3D (WebGL is off). The panel lists every item.</div>
  }
  return (
    <div
      className={cn('outline-none', className)}
      tabIndex={0}
      role="img"
      aria-label={`3D map of ${points.length} saved items in ${clusters.length} groups. The side panel lists the same items.`}
      onKeyDown={e => {
        if (e.key === 'r' || e.key === 'R') reset()
        if (e.key === 'Escape') onSelect(null)
        if (e.key === '+' || e.key === '=') zoom(0.7)
        if (e.key === '-') zoom(1.4)
      }}
    >
      <div ref={host} className="absolute inset-0" />
      <div className="absolute bottom-3 right-3 flex flex-col overflow-hidden rounded-lg border bg-background shadow-sm">
        <button type="button" aria-label="Zoom in" onClick={() => zoom(0.7)} className="grid size-8 cursor-pointer place-items-center hover:bg-muted"><Plus className="size-4" /></button>
        <button type="button" aria-label="Zoom out" onClick={() => zoom(1.4)} className="grid size-8 cursor-pointer place-items-center border-t hover:bg-muted"><Minus className="size-4" /></button>
        <button type="button" aria-label="Reset view" onClick={reset} className="grid size-8 cursor-pointer place-items-center border-t hover:bg-muted"><Maximize2 className="size-4" /></button>
      </div>
    </div>
  )
}
