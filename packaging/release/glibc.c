/* glibc 2.43 gave these functions a new version. Link the one that every
 * x86_64 glibc has, so that the download also starts on older systems. */
__asm__(".symver old_acosf, acosf@GLIBC_2.2.5");
__asm__(".symver old_asinf, asinf@GLIBC_2.2.5");
__asm__(".symver old_atan2f, atan2f@GLIBC_2.2.5");
float old_acosf(float), old_asinf(float), old_atan2f(float, float);
float __wrap_acosf(float x) { return old_acosf(x); }
float __wrap_asinf(float x) { return old_asinf(x); }
float __wrap_atan2f(float y, float x) { return old_atan2f(y, x); }
