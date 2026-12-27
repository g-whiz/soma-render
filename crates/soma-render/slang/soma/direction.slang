public static const float PI = 3.14159265358979323846;

float3x3 frameAround(float3 normal)
{
    float side = normal.z < 0.0 ? -1.0 : 1.0;
    float a = -1.0 / (side + normal.z);
    float b = normal.x * normal.y * a;
    return float3x3(
        float3(1.0 + side * normal.x * normal.x * a, side * b, -side * normal.x),
        float3(b, side + normal.y * normal.y * a, -normal.y),
        normal);
}

public float3 toWorld(float3 normal, float3 local)
{
    return normalize(mul(local, frameAround(normal)));
}

public float3 toLocal(float3 normal, float3 world)
{
    return mul(frameAround(normal), world);
}

public float3 directionWithCosine(float2 random)
{
    float radius = sqrt(random.x);
    float angle = 2.0 * PI * random.y;
    return float3(radius * cos(angle), radius * sin(angle), sqrt(1.0 - random.x));
}

public float3 directionInCone(float3 axis, float haversine, float2 random)
{
    float height = random.x * haversine;
    float radius = 2.0 * sqrt(max(height * (1.0 - height), 0.0));
    float angle = 2.0 * PI * random.y;
    return toWorld(axis, float3(radius * cos(angle), radius * sin(angle), 1.0 - 2.0 * height));
}

public float solidAngleOfCone(float haversine)
{
    return 4.0 * PI * haversine;
}
