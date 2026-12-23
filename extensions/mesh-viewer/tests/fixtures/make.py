"""Makes the files here with VTK, and the list of what it says about them. python make.py FOLDER"""
import math, os, sys
import vtk
from vtk.util.numpy_support import numpy_to_vtk
import numpy as np

folder = sys.argv[1]
expected = []


def path(name):
    return os.path.join(folder, name)


def fields(data):
    """A number and a vector on the points, and a number on the cells."""
    points = np.array([data.GetPoint(i) for i in range(data.GetNumberOfPoints())])
    x, y, z = points.T
    p = np.sin(1.3 * x) + 0.5 * np.cos(y) + 0.3 * z * z
    for name, values in [("p", p), ("flow", np.stack([y, -x, 0 * z + 0.2], 1))]:
        array = numpy_to_vtk(values.astype(np.float32), deep=1)
        array.SetName(name)
        data.GetPointData().AddArray(array)
    array = numpy_to_vtk(np.arange(data.GetNumberOfCells()) % 3, deep=1)
    array.SetName("material")
    data.GetCellData().AddArray(array)
    return data


def area(port):
    triangles = vtk.vtkTriangleFilter()
    triangles.SetInputConnection(port)
    triangles.PassLinesOff()
    triangles.PassVertsOff()
    mass = vtk.vtkMassProperties()
    mass.SetInputConnection(triangles.GetOutputPort())
    triangles.Update()
    if triangles.GetOutput().GetNumberOfPolys() == 0:
        return 0.0
    mass.Update()
    return mass.GetSurfaceArea()


def expect(name, data):
    source = vtk.vtkTrivialProducer()
    source.SetOutput(data)
    surface = vtk.vtkDataSetSurfaceFilter()
    surface.SetNonlinearSubdivisionLevel(0)
    surface.SetInputConnection(source.GetOutputPort())
    low, high = data.GetBounds()[:2]
    plane = vtk.vtkPlane()
    plane.SetOrigin((low + high) / 2, 0, 0)
    plane.SetNormal(1, 0, 0)
    cutter = vtk.vtkCutter()
    cutter.SetCutFunction(plane)
    cutter.SetInputConnection(source.GetOutputPort())
    first, last = data.GetPointData().GetArray("p").GetRange()
    contour = vtk.vtkContourFilter()
    contour.SetInputConnection(source.GetOutputPort())
    contour.SetInputArrayToProcess(0, 0, 0, 0, "p")
    contour.SetValue(0, (first + last) / 2)
    is_flat = data.GetBounds()[5] - data.GetBounds()[4] < 1e-6
    # A flat mesh has lines there, and is itself still drawn with a contour.
    outside = area(surface.GetOutputPort())
    slice_ = 0 if is_flat else area(cutter.GetOutputPort())
    level = outside if is_flat else area(contour.GetOutputPort())
    numbers = [data.GetNumberOfPoints(), data.GetNumberOfCells(), outside, slice_, level, first, last]
    expected.append(" ".join([name] + [f"{v:.7g}" for v in numbers]))


def legacy(name, data, writer, binary=True, version=None):
    writer.SetFileName(path(name))
    writer.SetInputData(data)
    writer.SetFileTypeToBinary() if binary else writer.SetFileTypeToASCII()
    if version:
        writer.SetFileVersion(version)
    writer.Write()
    expect(name, data)


def xml(name, data, writer, mode="appended", raw=True, pack="zlib", wide=False, big=False):
    writer.SetFileName(path(name))
    writer.SetInputData(data)
    {"appended": writer.SetDataModeToAppended, "binary": writer.SetDataModeToBinary, "ascii": writer.SetDataModeToAscii}[mode]()
    writer.SetEncodeAppendedData(not raw)
    {"zlib": writer.SetCompressorTypeToZLib, "lz4": writer.SetCompressorTypeToLZ4, "": writer.SetCompressorTypeToNone}[pack]()
    writer.SetHeaderTypeToUInt64() if wide else writer.SetHeaderTypeToUInt32()
    writer.SetByteOrderToBigEndian() if big else writer.SetByteOrderToLittleEndian()
    writer.Write()
    expect(name, data)


def solid(kind, n=4):
    """A block of cells of one kind."""
    source = vtk.vtkCellTypeSource()
    source.SetCellType(kind)
    source.SetBlocksDimensions(n, n - 1, 2)
    source.Update()
    data = vtk.vtkUnstructuredGrid()
    data.DeepCopy(source.GetOutput())
    for owner in (data.GetPointData(), data.GetCellData()):
        while owner.GetNumberOfArrays():
            owner.RemoveArray(0)
    return fields(data)


def image(size=(8, 6, 5)):
    data = vtk.vtkImageData()
    data.SetDimensions(*size)
    data.SetSpacing(0.5, 0.4, 0.3)
    data.SetOrigin(-1, 2, 0.5)
    return fields(data)


def rectilinear():
    data = vtk.vtkRectilinearGrid()
    data.SetDimensions(6, 5, 4)
    for name, count in (("X", 6), ("Y", 5), ("Z", 4)):
        getattr(data, f"Set{name}Coordinates")(numpy_to_vtk(np.arange(count) ** 1.5 * 0.4, deep=1))
    return fields(data)


def curved(size=(10, 6, 5)):
    data = vtk.vtkStructuredGrid()
    data.SetDimensions(*size)
    points = vtk.vtkPoints()
    for k in range(size[2]):
        for j in range(size[1]):
            for i in range(size[0]):
                angle, r = i * 0.3, 1 + j * 0.2
                points.InsertNextPoint(r * math.cos(angle), r * math.sin(angle), k * 0.3)
    data.SetPoints(points)
    return fields(data)


def ball():
    source = vtk.vtkSphereSource()
    source.SetThetaResolution(24)
    source.SetPhiResolution(16)
    source.Update()
    data = vtk.vtkPolyData()
    data.DeepCopy(source.GetOutput())
    data.GetPointData().RemoveArray("Normals")
    return fields(data)


def polyhedra():
    data = vtk.vtkUnstructuredGrid()
    points = vtk.vtkPoints()
    for k in range(2):
        for j in range(2):
            for i in range(4):
                points.InsertNextPoint(i, j + 0.1 * i, k)
    data.SetPoints(points)
    for i in range(3):
        p = [i, i + 1, i + 5, i + 4, i + 8, i + 9, i + 13, i + 12]
        faces = [[0, 4, 7, 3], [1, 2, 6, 5], [0, 1, 5, 4], [3, 7, 6, 2], [0, 3, 2, 1], [4, 5, 6, 7]]
        stream = vtk.vtkIdList()
        stream.InsertNextId(6)
        for face in faces:
            stream.InsertNextId(4)
            [stream.InsertNextId(p[q]) for q in face]
        data.InsertNextCell(vtk.VTK_POLYHEDRON, stream)
    return fields(data)


def beam():
    """Bends, with a stress of six numbers."""
    data = solid(vtk.VTK_HEXAHEDRON, 5)
    points = np.array([data.GetPoint(i) for i in range(data.GetNumberOfPoints())])
    x, y, z = points.T
    for name, values in [
        ("displacement", np.stack([0 * x, 0 * x, -0.001 * x * x], 1)),
        ("stress", np.stack([x, 0 * x, 0 * x, y, 0 * x, z], 1)),
    ]:
        array = numpy_to_vtk(values, deep=1)
        array.SetName(name)
        data.GetPointData().AddArray(array)
    return data


grid, poly = vtk.vtkUnstructuredGridWriter, vtk.vtkPolyDataWriter
old, new = vtk.vtkDataWriter.VTK_LEGACY_READER_VERSION_4_2, vtk.vtkDataWriter.VTK_LEGACY_READER_VERSION_5_1
legacy("hexa_old.vtk", solid(vtk.VTK_HEXAHEDRON), grid(), version=old)
legacy("hexa_new.vtk", solid(vtk.VTK_HEXAHEDRON), grid(), version=new)
legacy("tetra_text.vtk", solid(vtk.VTK_TETRA, 3), grid(), binary=False, version=old)
legacy("wedge_text.vtk", solid(vtk.VTK_WEDGE, 3), grid(), binary=False, version=new)
legacy("ball_old.vtk", ball(), poly(), version=old)
legacy("ball_text.vtk", ball(), poly(), binary=False)
legacy("image.vtk", image(), vtk.vtkStructuredPointsWriter())
legacy("image_text.vtk", image(), vtk.vtkStructuredPointsWriter(), binary=False)
legacy("image_flat.vtk", image((12, 9, 1)), vtk.vtkStructuredPointsWriter())
legacy("axes.vtk", rectilinear(), vtk.vtkRectilinearGridWriter())
legacy("curved.vtk", curved(), vtk.vtkStructuredGridWriter())
legacy("polyhedra.vtk", polyhedra(), grid(), version=old)
writer = vtk.vtkXMLUnstructuredGridWriter
xml("hexa_raw.vtu", solid(vtk.VTK_HEXAHEDRON), writer())
xml("hexa_wide.vtu", solid(vtk.VTK_HEXAHEDRON), writer(), raw=False, wide=True)
xml("voxel_lz4.vtu", solid(vtk.VTK_VOXEL), writer(), pack="lz4")
xml("tetra_inline.vtu", solid(vtk.VTK_TETRA, 3), writer(), mode="binary")
xml("tetra_plain.vtu", solid(vtk.VTK_TETRA, 3), writer(), mode="binary", pack="")
xml("pyramid_text.vtu", solid(vtk.VTK_PYRAMID, 3), writer(), mode="ascii")
xml("wedge_big.vtu", solid(vtk.VTK_WEDGE), writer(), pack="", big=True, wide=True)
xml("quads.vtu", solid(vtk.VTK_QUAD), writer())
xml("tetra_curved.vtu", solid(vtk.VTK_QUADRATIC_TETRA, 3), writer())
xml("polyhedra.vtu", polyhedra(), writer(), mode="ascii")
xml("beam.vtu", beam(), writer())
xml("ball.vtp", ball(), vtk.vtkXMLPolyDataWriter())
xml("image.vti", image(), vtk.vtkXMLImageDataWriter())
xml("axes.vtr", rectilinear(), vtk.vtkXMLRectilinearGridWriter())
xml("curved.vts", curved(), vtk.vtkXMLStructuredGridWriter(), pack="lz4")
for i in range(3):
    data = image((6, 6, 4 + i))
    grid_filter = vtk.vtkAppendFilter()
    grid_filter.AddInputData(data)
    grid_filter.Update()
    xml(f"run_{i}.vtu", grid_filter.GetOutput(), writer())
expected[-3:] = []
with open(path("run.pvd"), "w") as file:
    steps = "".join(f'<DataSet timestep="{i / 4}" group="" part="0" file="run_{i}.vtu"/>\n' for i in range(3))
    file.write(f'<?xml version="1.0"?>\n<VTKFile type="Collection" version="0.1">\n<Collection>\n{steps}</Collection>\n</VTKFile>\n')

# In two halves, of which the second does not start at 0.
data = image((9, 5, 5))
pieces = ""
for i, (first, last) in enumerate([(0, 4), (4, 8)]):
    half = vtk.vtkExtractVOI()
    half.SetInputData(data)
    half.SetVOI(first, last, 0, 4, 0, 4)
    half.Update()
    part = vtk.vtkXMLImageDataWriter()
    part.SetInputData(half.GetOutput())
    part.SetFileName(path(f"parts_{i}.vti"))
    part.Write()
    pieces += f'<Piece Extent="{first} {last} 0 4 0 4" Source="parts_{i}.vti"/>\n'
with open(path("parts.pvti"), "w") as file:
    file.write(f'<?xml version="1.0"?>\n<VTKFile type="PImageData" version="0.1">\n<PImageData WholeExtent="0 8 0 4 0 4" GhostLevel="0" Origin="-1 2 0.5" Spacing="0.5 0.4 0.3">\n{pieces}</PImageData>\n</VTKFile>\n')

blocks = vtk.vtkMultiBlockDataSet()
blocks.SetBlock(0, solid(vtk.VTK_HEXAHEDRON, 3))
blocks.SetBlock(1, ball())
several = vtk.vtkXMLMultiBlockDataWriter()
several.SetInputData(blocks)
several.SetFileName(path("blocks.vtm"))
several.Write()

with open(path("expected.txt"), "w") as file:
    file.write("\n".join(expected) + "\n")
