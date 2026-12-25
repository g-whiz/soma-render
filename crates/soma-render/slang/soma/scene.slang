public struct SceneData
{
    public RaytracingAccelerationStructure surfaces;
    public StructuredBuffer<float> points;
    public StructuredBuffer<uint4> triangles;
    public StructuredBuffer<uint4> instances;
    public StructuredBuffer<float4> normalTransforms;
}

public struct Hit
{
    public bool isFound;
    public float distance;
    public uint instance;
    public uint triangle;
}

public struct SurfacePoint
{
    public float2 uv;
    public float distance;
    public float3 geometricNormal;
}

float3 loadPoint(SceneData scene, uint index)
{
    return float3(scene.points[3 * index], scene.points[3 * index + 1], scene.points[3 * index + 2]);
}

float3 unitVector(float3 direction)
{
    float largest = max(abs(direction.x), max(abs(direction.y), abs(direction.z)));
    return largest > 0.0 ? normalize(direction / largest) : float3(0.0);
}

public SurfacePoint surfacePoint(SceneData scene, Hit hit)
{
    uint4 instance = scene.instances[hit.instance];
    uint3 corners = instance.x + scene.triangles[instance.y + hit.triangle].xyz;
    float3 first = loadPoint(scene, corners.x);
    float3 edge1 = unitVector(loadPoint(scene, corners.y) - first);
    float3 edge2 = unitVector(loadPoint(scene, corners.z) - first);
    float3 normal = unitVector(cross(edge1, edge2));

    SurfacePoint point;
    point.uv = float2(0.0);
    point.distance = hit.distance;
    point.geometricNormal = unitVector(float3(
        dot(scene.normalTransforms[3 * hit.instance].xyz, normal),
        dot(scene.normalTransforms[3 * hit.instance + 1].xyz, normal),
        dot(scene.normalTransforms[3 * hit.instance + 2].xyz, normal)));
    return point;
}
